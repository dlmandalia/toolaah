//! M38 NoteService: CN/DN issue, own series per issuer per FY, `-Rn` edit, cancel-burn (FR-127, FR-129, FR-45).
//!
//! Lock order inside every operation is `series -> settlement -> note -> note_number`
//! (04-lld/05-delta-v027-txn.md §1, ADR-020 §6). No events: the caller owns the txn (U2.27/U2.28).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use toolaah_ports::{
    Clock, Db, Error, ErrorCode, IstDate, Note, NoteDirection, NoteFilter, NoteId, NoteKind,
    NoteService, NoteStatus, Settings, SettlementId, Source, Tx, WriteCtx,
};
use toolaah_types::{IssuerId, Money, PartyId, Qty, TradeId, Version};

/// Settings key: issuer id used when the settled booking has no invoice yet (D-631).
pub const DEFAULT_ISSUER_KEY: &str = "default_issuer";
/// Settings key: `{"<issuer_id>": {"<fy>": {"CN": <last_no>, "DN": <last_no>}}}` (FR-47).
pub const SERIES_SEED_KEY: &str = "notes.series_seed";
/// Settings key: note number template with `{kind}`, `{fy}` and `{n}`.
pub const NUMBER_FORMAT_KEY: &str = "notes.number_format";
/// Template used when `notes.number_format` is absent.
pub const DEFAULT_NUMBER_FORMAT: &str = "{kind}/{fy}/{n}";

/// A note row and the FR-45 round-off of its amount; the only money is `amount_rupee` (FR-129).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteRecord {
    /// The `note` row (sql/0200 `note`).
    pub note: Note,
    /// `rounded - unrounded` in paise, shown as the round-off line (FR-45).
    pub round_off: Money,
}

/// What a settlement hands to `issue`: the 14-field inputs before rounding (FR-127).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IssueRequest {
    /// `note.settlement_id`.
    pub settlement_id: SettlementId,
    /// The settled booking; its invoice issuer picks the series (D-631).
    pub trade: TradeId,
    /// FR-127 party.
    pub party: PartyId,
    /// FR-127 booking serial (sql/0003 `trade.serial`).
    pub booking_serial: i32,
    /// FR-127 reason.
    pub reason: Option<String>,
    /// FR-127 qty, 1e-4 base unit.
    pub qty: Qty,
    /// FR-127 booked MCX (sell net), paise per kg.
    pub booked_mcx: Money,
    /// FR-127 sq-off MCX (buyback net), paise per kg.
    pub sqoff_mcx: Money,
    /// FR-127 diff/kg, paise per kg.
    pub diff_per_kg: Money,
    /// Unrounded amount in paise: > 0 is DN (party pays), < 0 is CN (we pay), 0 is no note.
    pub amount: Money,
    /// FR-127 source (`wa|ui`).
    pub source: Source,
}

/// Result of `issue`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issued {
    /// A note was issued with a new number.
    Note(NoteRecord),
    /// Zero amount: nothing written, no number taken (ADR-020 §3).
    NoNote,
}

/// A locked `series` row (sql/0004 `series`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SeriesRow {
    /// `series.id`.
    pub id: i64,
    /// `series.next_no`.
    pub next_no: i32,
}

/// The `note_number` row of a note (sql/0200 `note_number`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NumberRef {
    /// `note_number.series_id`.
    pub series_id: i64,
    /// `note_number.n`.
    pub n: i32,
    /// `note_number.rev`.
    pub rev: i16,
}

/// A note read under `FOR UPDATE`, with its own `note_number` row (`None` on a CANCELLED row).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockedNote {
    /// The row; `note.status` and `note.version` are the values under the lock.
    pub record: NoteRecord,
    /// The `note_number` row whose `note_id` is this note.
    pub number: Option<NumberRef>,
}

/// Statements NoteService runs; one method per statement, each inside the caller's `tx`.
pub trait NoteStore: Send + Sync {
    /// Issuer of the invoice of the booking being settled, `None` when it has no invoice (D-631):
    /// `SELECT i.issuer_id FROM invoice i JOIN invoice_line l ON .. WHERE l.trade_id = $1` (no lock).
    fn invoice_issuer(
        &self,
        tx: &mut Box<dyn Tx>,
        trade: TradeId,
    ) -> impl Future<Output = Result<Option<IssuerId>, Error>> + Send;
    /// Series upsert + lock: `INSERT INTO series (issuer_id, kind, fy, next_no) VALUES ($1, $2, $3,
    /// $4) ON CONFLICT DO NOTHING`, then `SELECT id, next_no FROM series WHERE issuer_id = $1 AND
    /// kind = $2 AND fy = $3 FOR UPDATE`. `seed_next` is used only when the row is created.
    fn series_lock(
        &self,
        tx: &mut Box<dyn Tx>,
        issuer: IssuerId,
        kind: NoteKind,
        fy: &str,
        seed_next: i32,
    ) -> impl Future<Output = Result<SeriesRow, Error>> + Send;
    /// Series advance on the locked row: `UPDATE series SET next_no = $2 + 1, version = version + 1,
    /// updated_at = now() WHERE id = $1 AND next_no = $2`; 0 rows is 2007 `SERIES_CONFLICT`.
    fn series_advance(
        &self,
        tx: &mut Box<dyn Tx>,
        series_id: i64,
        n: i32,
    ) -> impl Future<Output = Result<(), Error>> + Send;
    /// Note insert: `INSERT INTO note (issuer_id, fy, settlement_id, note_date, kind, party_id,
    /// booking_serial, reason, qty, booked_mcx_paise, sqoff_mcx_paise, diff_paise_per_kg,
    /// amount_rupee, direction, source, note_number, status, supersedes_note_id, reverses_note_id)
    /// VALUES (..) RETURNING id`. `record.note.id` and `version` are ignored (identity, default 1).
    fn note_insert(
        &self,
        tx: &mut Box<dyn Tx>,
        record: &NoteRecord,
    ) -> impl Future<Output = Result<NoteId, Error>> + Send;
    /// Number insert: `INSERT INTO note_number (series_id, n, rev, state, note_id) VALUES ($1, $2,
    /// $3, 'ISSUED', $4)`; 23505 on `(series_id, n, rev)` is 2007 `SERIES_CONFLICT`.
    fn number_insert(
        &self,
        tx: &mut Box<dyn Tx>,
        number: NumberRef,
        note: NoteId,
    ) -> impl Future<Output = Result<(), Error>> + Send;
    /// Note lock: `SELECT note.*, nn.series_id, nn.n, nn.rev FROM note LEFT JOIN note_number nn ON
    /// nn.note_id = note.id WHERE note.id = $1 FOR UPDATE OF note`; `None` when no such note.
    fn note_lock(
        &self,
        tx: &mut Box<dyn Tx>,
        id: NoteId,
    ) -> impl Future<Output = Result<Option<LockedNote>, Error>> + Send;
    /// Mark superseded, status only: `UPDATE note SET status = 'SUPERSEDED', version = version + 1,
    /// updated_at = now() WHERE id = $1 AND status = 'ISSUED'`; returns the row count.
    fn note_supersede(
        &self,
        tx: &mut Box<dyn Tx>,
        id: NoteId,
    ) -> impl Future<Output = Result<u64, Error>> + Send;
    /// Highest rev of a number: `SELECT max(rev) FROM note_number WHERE series_id = $1 AND n = $2`.
    fn max_rev(
        &self,
        tx: &mut Box<dyn Tx>,
        series_id: i64,
        n: i32,
    ) -> impl Future<Output = Result<i16, Error>> + Send;
    /// Burn: `UPDATE note_number SET state = 'BURNED' WHERE series_id = $1 AND n = $2`; returns the
    /// row count.
    fn burn(
        &self,
        tx: &mut Box<dyn Tx>,
        series_id: i64,
        n: i32,
    ) -> impl Future<Output = Result<u64, Error>> + Send;
    /// Read one note, no lock: `SELECT * FROM note WHERE id = $1`.
    fn note_get(
        &self,
        id: NoteId,
    ) -> impl Future<Output = Result<Option<NoteRecord>, Error>> + Send;
    /// Read notes, no lock: `SELECT * FROM note WHERE ($1 IS NULL OR kind = $1) AND ($2 IS NULL OR
    /// issuer_id = $2) AND ($3 IS NULL OR fy = $3) ORDER BY id`.
    fn note_list(
        &self,
        filter: &NoteFilter,
    ) -> impl Future<Output = Result<Vec<NoteRecord>, Error>> + Send;
}

/// CN/DN notes over a [`NoteStore`]; implements the M38 `NoteService` port.
pub struct Notes<S: NoteStore> {
    db: Arc<dyn Db>,
    settings: Arc<dyn Settings>,
    clock: Arc<dyn Clock>,
    store: S,
}

impl<S: NoteStore> Notes<S> {
    /// Builds the service from its ports and store.
    pub fn new(
        db: Arc<dyn Db>,
        settings: Arc<dyn Settings>,
        clock: Arc<dyn Clock>,
        store: S,
    ) -> Notes<S> {
        Notes {
            db,
            settings,
            clock,
            store,
        }
    }

    /// Issues a CN or DN for one settlement inside the caller's `tx` (FR-127; txn §2 steps 5-7).
    pub async fn issue(&self, tx: &mut Box<dyn Tx>, req: &IssueRequest) -> Result<Issued, Error> {
        let _ = (tx, req, &self.db, &self.settings, &self.clock, &self.store);
        Err(unbuilt())
    }

    /// `-Rn` edit inside the caller's `tx`: vN SUPERSEDED first, then a new ISSUED rev (G11-R).
    pub async fn edit_in(
        &self,
        tx: &mut Box<dyn Tx>,
        id: NoteId,
        expected: Version,
        reason: Option<String>,
    ) -> Result<NoteRecord, Error> {
        let _ = (tx, id, expected, reason);
        Err(unbuilt())
    }

    /// Cancel inside the caller's `tx`: vN SUPERSEDED first, a CANCELLED reversal, then burn `n` (G11-C).
    pub async fn cancel_in(
        &self,
        tx: &mut Box<dyn Tx>,
        id: NoteId,
        expected: Version,
    ) -> Result<NoteRecord, Error> {
        let _ = (tx, id, expected);
        Err(unbuilt())
    }
}

/// D-631: the invoice issuer of the settled booking, else Settings `default_issuer` (1001 if unset).
pub async fn resolve_issuer<S: NoteStore>(
    store: &S,
    tx: &mut Box<dyn Tx>,
    settings: &dyn Settings,
    trade: TradeId,
) -> Result<IssuerId, Error> {
    let _ = (store, tx, settings, trade);
    Err(unbuilt())
}

/// The `series.fy` label `YY-YY` of an IST date; the FY starts on 1 Apr.
pub fn fy_label(day: IstDate) -> String {
    let _ = day;
    String::new()
}

impl NoteRecord {
    /// The note total: the rounded amount, with no tax added (FR-129).
    pub fn total(&self) -> i64 {
        0
    }

    /// Label/value pairs of the 14 FR-127 fields, the round-off and the total; no tax line (FR-129).
    pub fn lines(&self) -> Vec<(&'static str, String)> {
        Vec::new()
    }
}

fn unbuilt() -> Error {
    Error::new(ErrorCode::Internal, "not built")
}

type PortFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

impl<S: NoteStore> NoteService for Notes<S> {
    fn get<'life0, 'async_trait>(&'life0 self, id: NoteId) -> PortFut<'async_trait, Note>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        let _ = id;
        Box::pin(async { Err(unbuilt()) })
    }

    fn list<'life0, 'async_trait>(
        &'life0 self,
        filter: NoteFilter,
    ) -> PortFut<'async_trait, Vec<Note>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        let _ = filter;
        Box::pin(async { Err(unbuilt()) })
    }

    fn edit<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: NoteId,
        expected: Version,
        reason: Option<String>,
    ) -> PortFut<'async_trait, Note>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let _ = (ctx, id, expected, reason);
        Box::pin(async { Err(unbuilt()) })
    }

    fn cancel<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: NoteId,
        expected: Version,
    ) -> PortFut<'async_trait, Note>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let _ = (ctx, id, expected);
        Box::pin(async { Err(unbuilt()) })
    }
}

#[allow(dead_code)]
fn _unused(_: NoteDirection, _: NoteStatus) {}

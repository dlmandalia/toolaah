//! M38 NoteService: CN/DN issue, own series per issuer per FY, `-Rn` edit, cancel-burn (FR-127, FR-129, FR-45).
//!
//! Lock order inside every operation is `series -> settlement -> note -> note_number`
//! (04-lld/05-delta-v027-txn.md §1, ADR-020 §6). No events: the caller owns the txn (U2.27/U2.28).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::iter::Peekable;
use std::pin::Pin;
use std::sync::Arc;

use toolaah_ports::{
    Clock, Db, Error, ErrorCode, FieldErr, IstDate, Note, NoteDirection, NoteFilter, NoteId,
    NoteKind, NoteService, NoteStatus, Settings, SettlementId, Source, Tx, WriteCtx,
};
use toolaah_types::{IssuerId, Money, PartyId, Qty, TradeId, TypesError, Version};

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
    /// `note.settlement_id`; `None` is a note with no settlement row (CR-043).
    pub settlement_id: Option<SettlementId>,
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
    Note(Box<NoteRecord>),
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
    /// A `None` `settlement_id` binds SQL NULL.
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
    /// Zero amount touches nothing and returns [`Issued::NoNote`].
    pub async fn issue(&self, tx: &mut Box<dyn Tx>, req: &IssueRequest) -> Result<Issued, Error> {
        let (kind, direction) = match req.amount.paise() {
            0 => return Ok(Issued::NoNote),
            a if a > 0 => (NoteKind::Dn, NoteDirection::Receivable),
            _ => (NoteKind::Cn, NoteDirection::Payable),
        };
        if !matches!(req.source, Source::Wa | Source::Ui) {
            return Err(validation("source", "note source must be wa or ui"));
        }
        // FR-45 once: |amount| half-up to the rupee, then the sign.
        let rounded = req.amount.round_rupee().map_err(overflow)?;
        // `rounded` is a whole multiple of 100 paise, so the division is exact.
        let amount_rupee = rounded.rounded.paise() / 100;
        let today = self.clock.today_ist();
        let fy = fy_label(today);
        let issuer = resolve_issuer(&self.store, tx, self.settings.as_ref(), req.trade).await?;
        let seed_next = self.seed_next(issuer, &fy, kind)?;
        let format = self.number_format()?;
        let series = self
            .store
            .series_lock(tx, issuer, kind, &fy, seed_next)
            .await?;
        let n = series.next_no;
        self.store.series_advance(tx, series.id, n).await?;
        let mut record = NoteRecord {
            note: Note {
                id: NoteId::new(0),
                issuer,
                fy: fy.clone(),
                settlement_id: req.settlement_id,
                version: Version::INITIAL,
                supersedes: None,
                reverses: None,
                note_date: today,
                kind,
                party: req.party,
                booking_serial: req.booking_serial,
                reason: req.reason.clone(),
                qty: req.qty,
                booked_mcx: req.booked_mcx,
                sqoff_mcx: req.sqoff_mcx,
                diff_per_kg: req.diff_per_kg,
                amount_rupee,
                direction,
                source: req.source,
                note_number: Some(render(&format, kind, &fy, n)),
                status: NoteStatus::Issued,
            },
            round_off: rounded.round_off,
        };
        record.note.id = self.store.note_insert(tx, &record).await?;
        let number = NumberRef {
            series_id: series.id,
            n,
            rev: 0,
        };
        self.store.number_insert(tx, number, record.note.id).await?;
        Ok(Issued::Note(Box::new(record)))
    }

    /// `-Rn` edit inside the caller's `tx`: vN SUPERSEDED first, then a new ISSUED rev with the
    /// same `n`, money and direction; only the reason may change (G11-R). No series advance.
    pub async fn edit_in(
        &self,
        tx: &mut Box<dyn Tx>,
        id: NoteId,
        expected: Version,
        reason: Option<String>,
    ) -> Result<NoteRecord, Error> {
        let (record, number) = self.lock_issued(tx, id, expected).await?;
        let rev = self
            .store
            .max_rev(tx, number.series_id, number.n)
            .await?
            .checked_add(1)
            .ok_or_else(|| Error::new(ErrorCode::Internal, "note rev overflow"))?;
        let base = base_number(&record.note, number.rev)?;
        self.supersede(tx, id).await?;
        let mut next = record;
        next.note.version = Version::INITIAL;
        next.note.supersedes = Some(id);
        next.note.reverses = None;
        next.note.status = NoteStatus::Issued;
        next.note.note_number = Some(format!("{base}-R{rev}"));
        if reason.is_some() {
            next.note.reason = reason;
        }
        next.note.id = self.store.note_insert(tx, &next).await?;
        let number = NumberRef { rev, ..number };
        self.store.number_insert(tx, number, next.note.id).await?;
        Ok(next)
    }

    /// Cancel inside the caller's `tx`: vN SUPERSEDED first, a CANCELLED reversal with no number,
    /// then every rev of `n` BURNED, never reused (G11-C).
    pub async fn cancel_in(
        &self,
        tx: &mut Box<dyn Tx>,
        id: NoteId,
        expected: Version,
    ) -> Result<NoteRecord, Error> {
        let (record, number) = self.lock_issued(tx, id, expected).await?;
        self.supersede(tx, id).await?;
        let mut reversal = record;
        reversal.note.version = Version::INITIAL;
        reversal.note.supersedes = Some(id);
        reversal.note.reverses = Some(id);
        reversal.note.status = NoteStatus::Cancelled;
        reversal.note.note_number = None;
        reversal.note.id = self.store.note_insert(tx, &reversal).await?;
        self.store.burn(tx, number.series_id, number.n).await?;
        Ok(reversal)
    }

    /// Note lock, then If-Match and the ISSUED recheck under the lock (2001 for either, G11).
    async fn lock_issued(
        &self,
        tx: &mut Box<dyn Tx>,
        id: NoteId,
        expected: Version,
    ) -> Result<(NoteRecord, NumberRef), Error> {
        let locked = self.store.note_lock(tx, id).await?.ok_or_else(not_found)?;
        if locked.record.note.version != expected {
            return Err(Error::new(ErrorCode::VersionStale, "note version is stale"));
        }
        if locked.record.note.status != NoteStatus::Issued {
            return Err(Error::new(ErrorCode::VersionStale, "note is not ISSUED"));
        }
        let number = locked
            .number
            .ok_or_else(|| Error::new(ErrorCode::Internal, "ISSUED note has no note_number"))?;
        Ok((locked.record, number))
    }

    /// ISSUED -> SUPERSEDED, status only; 0 rows means another writer got there first (2001).
    async fn supersede(&self, tx: &mut Box<dyn Tx>, id: NoteId) -> Result<(), Error> {
        match self.store.note_supersede(tx, id).await? {
            0 => Err(Error::new(ErrorCode::VersionStale, "note is not ISSUED")),
            _ => Ok(()),
        }
    }

    /// `next_no` for a new series row: Settings seed `last_no + 1` (FR-47), else 1.
    /// Public for M38 settle (U2.27), CR-043.
    pub fn seed_next(&self, issuer: IssuerId, fy: &str, kind: NoteKind) -> Result<i32, Error> {
        let Some(text) = setting(self.settings.as_ref(), SERIES_SEED_KEY)? else {
            return Ok(1);
        };
        let bad = || {
            validation(
                SERIES_SEED_KEY,
                "must be {\"<issuer_id>\": {\"<fy>\": {\"CN\"|\"DN\": <last_no>}}}",
            )
        };
        let root = parse_json(&text).ok_or_else(bad)?;
        let last = field(&root, &issuer.get().to_string())
            .and_then(|v| v.map_or(Some(None), |v| field(v, fy)))
            .and_then(|v| v.map_or(Some(None), |v| field(v, kind_code(kind))))
            .ok_or_else(bad)?;
        match last {
            None => Ok(1),
            Some(Json::Int(n)) => i32::try_from(*n)
                .ok()
                .filter(|n| *n >= 0)
                .and_then(|n| n.checked_add(1))
                .ok_or_else(bad),
            Some(_) => Err(bad()),
        }
    }

    /// Settings `notes.number_format`, else `{kind}/{fy}/{n}`; it must contain `{n}`.
    /// Public for M38 settle (U2.27), CR-043.
    pub fn number_format(&self) -> Result<String, Error> {
        let Some(text) = setting(self.settings.as_ref(), NUMBER_FORMAT_KEY)? else {
            return Ok(DEFAULT_NUMBER_FORMAT.to_owned());
        };
        match parse_json(&text) {
            Some(Json::Str(f)) if f.contains("{n}") => Ok(f),
            _ => Err(validation(
                NUMBER_FORMAT_KEY,
                "must be a JSON string containing {n}",
            )),
        }
    }
}

/// D-631: the invoice issuer of the settled booking, else Settings `default_issuer`; with neither,
/// or an unparsable `default_issuer`, 1001 `VALIDATION`. There is no built-in issuer.
pub async fn resolve_issuer<S: NoteStore>(
    store: &S,
    tx: &mut Box<dyn Tx>,
    settings: &dyn Settings,
    trade: TradeId,
) -> Result<IssuerId, Error> {
    if let Some(issuer) = store.invoice_issuer(tx, trade).await? {
        return Ok(issuer);
    }
    let text = setting(settings, DEFAULT_ISSUER_KEY)?.ok_or_else(|| {
        validation(
            DEFAULT_ISSUER_KEY,
            "booking has no invoice and default_issuer is not set",
        )
    })?;
    let id = match parse_json(&text) {
        Some(Json::Int(i)) => Some(i),
        Some(Json::Str(s)) => s.parse::<i64>().ok(),
        _ => None,
    };
    id.filter(|i| *i > 0)
        .map(IssuerId::new)
        .ok_or_else(|| validation(DEFAULT_ISSUER_KEY, "default_issuer is not an issuer id"))
}

/// The `series.fy` label `YY-YY` of an IST date; the FY starts on 1 Apr, so 31 Mar belongs to
/// the FY that started the previous 1 Apr.
pub fn fy_label(day: IstDate) -> String {
    let start = if day.month >= 4 {
        day.year
    } else {
        day.year.saturating_sub(1)
    };
    format!(
        "{:02}-{:02}",
        start.rem_euclid(100),
        start.saturating_add(1).rem_euclid(100)
    )
}

impl NoteRecord {
    /// The note total: the signed rounded amount, with no tax added (FR-129).
    pub fn total(&self) -> i64 {
        self.note.amount_rupee
    }

    /// Label/value pairs of the 14 FR-127 fields, the round-off and the total; no tax line
    /// (FR-129). Amount and total are shown unsigned; the direction says who pays.
    pub fn lines(&self) -> Vec<(&'static str, String)> {
        let n = &self.note;
        let d = n.note_date;
        vec![
            ("Date", format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)),
            ("Type", kind_code(n.kind).to_owned()),
            ("Party", n.party.get().to_string()),
            ("Booking serial", n.booking_serial.to_string()),
            ("Reason", n.reason.clone().unwrap_or_default()),
            ("Qty", decimal(n.qty.e4(), 4)),
            ("Booked MCX", decimal(n.booked_mcx.paise(), 2)),
            ("Sq-off MCX", decimal(n.sqoff_mcx.paise(), 2)),
            ("Diff/kg", decimal(n.diff_per_kg.paise(), 2)),
            ("Amount", n.amount_rupee.unsigned_abs().to_string()),
            ("Direction", direction_code(n.direction).to_owned()),
            ("Source", source_code(n.source).to_owned()),
            ("Note no.", n.note_number.clone().unwrap_or_default()),
            ("Status", status_code(n.status).to_owned()),
            ("Round-off", decimal(self.round_off.paise(), 2)),
            ("Total", self.total().unsigned_abs().to_string()),
        ]
    }
}

/// Stored base number of a note: its display without the `-R<rev>` suffix.
fn base_number(note: &Note, rev: i16) -> Result<String, Error> {
    let shown = note.note_number.as_deref().unwrap_or_default();
    let base = match rev {
        0 => Some(shown),
        _ => shown.strip_suffix(&format!("-R{rev}")),
    };
    base.filter(|b| !b.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| Error::new(ErrorCode::Internal, "note number does not match its rev"))
}

/// Fills `{kind}`, `{fy}` and `{n}` in the number template.
/// Public for M38 settle (U2.27), CR-043.
pub fn render(format: &str, kind: NoteKind, fy: &str, n: i32) -> String {
    format
        .replace("{kind}", kind_code(kind))
        .replace("{fy}", fy)
        .replace("{n}", &n.to_string())
}

/// `value` of a setting, `None` when the key is absent (`NOT_FOUND`).
fn setting(settings: &dyn Settings, key: &str) -> Result<Option<String>, Error> {
    match settings.get(key) {
        Ok(s) => Ok(Some(s.value)),
        Err(e) if e.code == ErrorCode::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// `v` with `places` implied decimals, e.g. paise as rupees.
fn decimal(v: i64, places: u32) -> String {
    let scale = 10_u64.pow(places);
    let abs = v.unsigned_abs();
    let sign = if v < 0 { "-" } else { "" };
    format!(
        "{sign}{}.{:0width$}",
        abs / scale,
        abs % scale,
        width = places as usize
    )
}

fn kind_code(k: NoteKind) -> &'static str {
    match k {
        NoteKind::Cn => "CN",
        NoteKind::Dn => "DN",
    }
}

fn direction_code(d: NoteDirection) -> &'static str {
    match d {
        NoteDirection::Receivable => "RECEIVABLE",
        NoteDirection::Payable => "PAYABLE",
    }
}

fn status_code(s: NoteStatus) -> &'static str {
    match s {
        NoteStatus::Issued => "ISSUED",
        NoteStatus::Superseded => "SUPERSEDED",
        NoteStatus::Cancelled => "CANCELLED",
    }
}

fn source_code(s: Source) -> &'static str {
    match s {
        Source::Wa => "wa",
        Source::Ui => "ui",
        // Issue accepts only `wa|ui` (sql/0200 `note.source`).
        _ => "-",
    }
}

fn validation(path: &'static str, rule: &'static str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, rule);
    e.fields.push(FieldErr::new(path, rule));
    e
}

fn not_found() -> Error {
    Error::new(ErrorCode::NotFound, "no such note")
}

fn overflow(_: TypesError) -> Error {
    Error::new(ErrorCode::Internal, "note amount overflows")
}

/// The JSON subset these Settings values use: objects, strings and integers (no serde here).
enum Json {
    Obj(Vec<(String, Json)>),
    Str(String),
    Int(i64),
}

type Chars<'a> = Peekable<std::str::Chars<'a>>;

/// Deepest object nesting accepted; the seed needs three.
const MAX_DEPTH: u8 = 8;

fn parse_json(text: &str) -> Option<Json> {
    let mut p = text.chars().peekable();
    let v = json_value(&mut p, 0)?;
    skip_ws(&mut p);
    p.next().is_none().then_some(v)
}

/// `Some(None)` when `v` is an object without `key`; `None` when `v` is not an object.
fn field<'a>(v: &'a Json, key: &str) -> Option<Option<&'a Json>> {
    match v {
        Json::Obj(fields) => Some(fields.iter().find(|(k, _)| k == key).map(|(_, v)| v)),
        _ => None,
    }
}

fn skip_ws(p: &mut Chars<'_>) {
    while p.next_if(char::is_ascii_whitespace).is_some() {}
}

fn json_value(p: &mut Chars<'_>, depth: u8) -> Option<Json> {
    if depth > MAX_DEPTH {
        return None;
    }
    skip_ws(p);
    match p.peek()? {
        '{' => {
            p.next();
            let mut fields = Vec::new();
            skip_ws(p);
            if p.next_if_eq(&'}').is_some() {
                return Some(Json::Obj(fields));
            }
            loop {
                skip_ws(p);
                if p.next()? != '"' {
                    return None;
                }
                let key = json_string(p)?;
                skip_ws(p);
                if p.next()? != ':' {
                    return None;
                }
                fields.push((key, json_value(p, depth.saturating_add(1))?));
                skip_ws(p);
                match p.next()? {
                    ',' => {}
                    '}' => return Some(Json::Obj(fields)),
                    _ => return None,
                }
            }
        }
        '"' => {
            p.next();
            json_string(p).map(Json::Str)
        }
        '-' | '0'..='9' => {
            let mut s = String::new();
            if let Some(c) = p.next_if_eq(&'-') {
                s.push(c);
            }
            while let Some(c) = p.next_if(char::is_ascii_digit) {
                s.push(c);
            }
            s.parse().ok().map(Json::Int)
        }
        _ => None,
    }
}

/// The rest of a string after its opening quote.
fn json_string(p: &mut Chars<'_>) -> Option<String> {
    let mut s = String::new();
    loop {
        match p.next()? {
            '"' => return Some(s),
            '\\' => s.push(match p.next()? {
                '"' => '"',
                '\\' => '\\',
                '/' => '/',
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                'b' => '\u{8}',
                'f' => '\u{c}',
                'u' => {
                    let hex: String = (0..4).map(|_| p.next()).collect::<Option<_>>()?;
                    char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?
                }
                _ => return None,
            }),
            c => s.push(c),
        }
    }
}

type PortFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

/// The M38 port; written out by hand because this crate has no `async-trait` dependency.
/// Edit and cancel run in their own transaction from `Db` (no events: U2.27).
impl<S: NoteStore> NoteService for Notes<S> {
    fn get<'life0, 'async_trait>(&'life0 self, id: NoteId) -> PortFut<'async_trait, Note>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let record = self.store.note_get(id).await?.ok_or_else(not_found)?;
            Ok(record.note)
        })
    }

    fn list<'life0, 'async_trait>(
        &'life0 self,
        filter: NoteFilter,
    ) -> PortFut<'async_trait, Vec<Note>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let records = self.store.note_list(&filter).await?;
            Ok(records.into_iter().map(|r| r.note).collect())
        })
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
        let _ = ctx;
        Box::pin(async move {
            let mut tx = self.db.tx().await?;
            let record = self.edit_in(&mut tx, id, expected, reason).await?;
            tx.commit().await?;
            Ok(record.note)
        })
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
        let _ = ctx;
        Box::pin(async move {
            let mut tx = self.db.tx().await?;
            let record = self.cancel_in(&mut tx, id, expected).await?;
            tx.commit().await?;
            Ok(record.note)
        })
    }
}

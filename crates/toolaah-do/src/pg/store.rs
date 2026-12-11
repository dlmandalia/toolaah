//! `PgDoStore`: `DoStore` over the pool; one txn per write (see the module doc for the lock order).
//! `PgPack` is its pack txn (CR-094).

use std::sync::Arc;

use sqlx::{PgConnection, PgExecutor, PgPool, Postgres, Transaction};
use toolaah_ports::{
    AadhaarLast4, Clock, Db, DocRef, Error, ErrorCode, Ledger, NewEvent, Settings, Tx, WriteCtx,
};
use toolaah_types::{DocId, TradeId, VaultId, Version};

use super::error::{DO_PACKED, DO_REISSUED, ambiguous, is_live_do_unique, map, unlinked};
use super::facts;
use super::ledger_tx::LedgerTx;
use super::link::{
    self, Alert, DO_NUMBER_INSERT_SQL, DOC_INSERT_SQL, DOC_VERSION_INSERT_SQL, INVOICE_ISSUER_SQL,
    INVOICE_LOCK_SQL, INVOICE_READ_SQL, INVOICE_STAMP_SQL, Link, TRADE_LOCK_SQL,
};
use super::series;
use crate::checks::DoFacts;
use crate::issue::{
    DoCollector, DoStore, IssuedDo, NewDo, NumberState, PackTxn, Reissue, TradeTerms,
};

/// `asset_chunk.bytes` limit; the snapshot is stored as one chunk (sql/0004).
const MAX_SNAPSHOT_BYTES: usize = 65536;

/// A trade's rates, formula (pricing type) and tax config as text (FR-94). Plain read, no lock.
const TRADE_TERMS_SQL: &str = "SELECT jsonb_build_object('premium_paise', premium_paise, 'mcx_paise', mcx_paise, 'gst_incl_price_paise', gst_incl_price_paise, 'spot_usd_oz_e4', spot_usd_oz_e4, 'spot_prem_usd_oz_e4', spot_prem_usd_oz_e4, 'fx_usd_inr_e4', fx_usd_inr_e4, 'duty_inr_per_unit_paise', duty_inr_per_unit_paise)::text, pricing_type, tax_profile::text FROM trade WHERE id = $1 AND NOT void";

/// State of one `(n, rev)` in a series. Plain read, no lock.
const NUMBER_STATE_SQL: &str =
    "SELECT state FROM do_number WHERE series_id = $1 AND n = $2 AND rev = $3";

/// Series of a DO's current `ISSUED` number: `doc.current_ver` -> `doc_version` -> `do_number`
/// (CR-103). Plain read, no lock.
const DO_SERIES_SQL: &str = "SELECT dn.series_id FROM doc d JOIN doc_version dv ON dv.doc_id = d.id AND dv.ver = d.current_ver JOIN do_number dn ON dn.doc_version_id = dv.id AND dn.state = 'ISSUED' WHERE d.id = $1 AND d.kind = 'DO'";

/// Series of the `ISSUED` number on a `doc_version`: the number a reissue burns (CR-103). Plain
/// read, no lock.
const VERSION_SERIES_SQL: &str =
    "SELECT series_id FROM do_number WHERE doc_version_id = $1 AND state = 'ISSUED'";

/// The pack replay (CR-095): the current version of DO `$1` when it is ISSUED or SENT and its
/// snapshot's trade ids are exactly `$2` (ascending, distinct). Plain read, no lock.
const REPLAY_SQL: &str = "SELECT d.version FROM doc d JOIN doc_version dv ON dv.doc_id = d.id AND dv.ver = d.current_ver WHERE d.id = $1 AND d.kind = 'DO' AND dv.state IN ('ISSUED', 'SENT') AND ARRAY(SELECT DISTINCT (t ->> 'trade_id')::bigint FROM jsonb_array_elements(dv.snapshot -> 'trades') t ORDER BY 1) = $2::bigint[]";

/// The `do_packed` event payload (CR-094), built in SQL like the conflict alert's (this crate has
/// no JSON library). Reads no table.
const PACKED_PAYLOAD_SQL: &str = "SELECT jsonb_build_object('kind', $1::text, 'doc_id', $2::bigint, 'number', $3::text, 'invoice_id', $4::bigint, 'trade_ids', to_jsonb($5::bigint[]))::text";

/// The `do_reissued` event payload (CR-094), built in SQL. Reads no table.
const REISSUED_PAYLOAD_SQL: &str = "SELECT jsonb_build_object('kind', $1::text, 'doc_id', $2::bigint, 'number', $3::text, 'burned', $4::text)::text";

/// The DO's one collector row (sql/0222; CR-086), after the stamp. Locks only its own new row and
/// the `doc` row this txn created, so it is not in `PACK_LOCK_SEQUENCE`.
const DO_COLLECTOR_INSERT_SQL: &str = "INSERT INTO do_collector (doc_id, collector_name, aadhaar_last4, letter_ref) VALUES ($1, $2, $3, $4)";

/// `DoStore` over Postgres.
#[derive(Clone)]
pub struct PgDoStore {
    pool: PgPool,
    clock: Arc<dyn Clock>,
    db: Arc<dyn Db>,
    ledger: Arc<dyn Ledger>,
}

/// Why the pack txn stopped: an error, or a link conflict on the invoice (alert after rollback).
#[allow(clippy::large_enum_variant)] // `Fail` carries `toolaah_ports::Error` by value.
enum Stop {
    Fail(Error),
    Conflict(i64),
}

impl From<Error> for Stop {
    fn from(e: Error) -> Stop {
        Stop::Fail(e)
    }
}

impl PgDoStore {
    /// A store over `pool`; `clock` gives the FY of a new DO's series (its IST pack day) and the
    /// alert time; `db` and `ledger` write the CR-082 conflict alert. `_settings` is no longer read:
    /// the series issuer is the linked invoice's (CR-103).
    pub fn new(
        pool: PgPool,
        _settings: Arc<dyn Settings>,
        clock: Arc<dyn Clock>,
        db: Arc<dyn Db>,
        ledger: Arc<dyn Ledger>,
    ) -> PgDoStore {
        PgDoStore {
            pool,
            clock,
            db,
            ledger,
        }
    }

    fn alert(&self) -> Alert<'_> {
        Alert {
            pool: &self.pool,
            db: self.db.as_ref(),
            ledger: self.ledger.as_ref(),
            clock: self.clock.as_ref(),
        }
    }

    /// FY label of a new DO's series: the Clock's IST day (CR-103).
    fn series_fy(&self) -> String {
        series::fy_label(self.clock.today_ist())
    }

    /// BEGIN READ COMMITTED, then `lock_timeout` 1 s for this txn (R2-3).
    async fn begin(&self) -> Result<Transaction<'static, Postgres>, Error> {
        let mut tx = self
            .pool
            .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
            .await
            .map_err(map)?;
        sqlx::query("SELECT set_config('lock_timeout', '1000ms', true)")
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        Ok(tx)
    }

    /// Stores the snapshot as a one-chunk COMPLETE asset in its own committed txn.
    async fn put_asset(&self, snapshot: &str) -> Result<(), Error> {
        let mut tx = self.begin().await?;
        sqlx::query(
            "INSERT INTO asset (sha256, size, chunks, mime, state) \
             VALUES (sha256(convert_to($1, 'UTF8')), octet_length(convert_to($1, 'UTF8')), 1, \
             'application/json', 'COMPLETE') ON CONFLICT DO NOTHING",
        )
        .bind(snapshot)
        .execute(&mut *tx)
        .await
        .map_err(map)?;
        sqlx::query(
            "INSERT INTO asset_chunk (sha256, seq, bytes) \
             VALUES (sha256(convert_to($1, 'UTF8')), 0, convert_to($1, 'UTF8')) \
             ON CONFLICT DO NOTHING",
        )
        .bind(snapshot)
        .execute(&mut *tx)
        .await
        .map_err(map)?;
        tx.commit().await.map_err(map)
    }

    /// BEGIN as [`Self::begin`], then `trade FOR UPDATE` on `ids` (ascending, distinct): pack step 1.
    async fn begin_locked(&self, ids: &[i64]) -> Result<Transaction<'static, Postgres>, Error> {
        let mut tx = self.begin().await?;
        sqlx::query(TRADE_LOCK_SQL)
            .bind(ids)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        Ok(tx)
    }

    /// The number and series FY of `new`; `VALIDATION` for a bad number or an oversized snapshot.
    /// Writes nothing.
    fn prepare(&self, new: &NewDo) -> Result<((i32, i16), String), Error> {
        let number = series::parse_number(&new.number)?;
        if new.snapshot.len() > MAX_SNAPSHOT_BYTES {
            return Err(Error::new(
                ErrorCode::Validation,
                "DO snapshot is over 65536 bytes",
            ));
        }
        Ok((number, self.series_fy()))
    }

    /// The pack writes on `tx`, whose trades are locked: the series issuer from the linked invoice
    /// (plain reads), the snapshot asset in its own committed txn (before any doc row), then
    /// [`Self::pack`]. Returns the txn, still open, with the doc and invoice ids. On a link conflict
    /// the txn is rolled back and then the alert written.
    async fn write(
        &self,
        mut tx: Transaction<'static, Postgres>,
        ids: &[i64],
        new: &NewDo,
    ) -> Result<(Transaction<'static, Postgres>, i64, i64), Error> {
        let (number, fy) = self.prepare(new)?;
        let issuer = invoice_issuer(&mut tx, ids).await?;
        self.put_asset(&new.snapshot).await?;
        match self.pack(&mut tx, issuer, &fy, number, ids, new).await {
            Ok((doc_id, invoice_id)) => Ok((tx, doc_id, invoice_id)),
            Err(Stop::Fail(e)) => Err(e),
            Err(Stop::Conflict(invoice_id)) => {
                tx.rollback().await.map_err(map)?;
                Err(self.alert().conflict(invoice_id, ids).await)
            }
        }
    }

    /// Appends one `action` event on doc `doc_id` at `version`, carrying `ctx`, through
    /// `Ledger::append` on `tx`, then commits `tx` (CR-094). The append is the txn's last statement,
    /// so `ledger_head` is its last lock.
    async fn append(
        &self,
        tx: Transaction<'static, Postgres>,
        ctx: &WriteCtx,
        action: &'static str,
        doc_id: i64,
        version: Version,
        after: String,
    ) -> Result<(), Error> {
        let mut event = NewEvent::new(
            self.clock.now_utc(),
            ctx.actor.clone(),
            ctx.source,
            action,
            "doc",
            doc_id.to_string(),
            version,
        );
        event.after = Some(after);
        event.msg_id = ctx.msg_id.clone();
        let mut tx: Box<dyn Tx> = Box::new(LedgerTx::new(tx));
        self.ledger.append(&mut tx, event).await?;
        tx.commit().await
    }

    /// The pack txn body after the trade lock (module doc, F8): doc (on `issuer`, the invoice's),
    /// doc_version, resolve and lock the invoice and re-resolve under the lock (any DO already on
    /// it is the conflict), series, do_number, the `do_id` stamp, then the `do_collector` row when
    /// `new.collector` is set. Returns the doc and invoice ids; the caller commits.
    async fn pack(
        &self,
        tx: &mut Transaction<'static, Postgres>,
        issuer: i64,
        fy: &str,
        (n, rev): (i32, i16),
        ids: &[i64],
        new: &NewDo,
    ) -> Result<(i64, i64), Stop> {
        let doc_id: i64 = sqlx::query_scalar(DOC_INSERT_SQL)
            .bind(issuer)
            .bind(new.vault_id.get())
            .bind(&new.number)
            .fetch_one(&mut **tx)
            .await
            .map_err(map)?;
        let (ver_id, snap_no): (i64, Option<String>) = sqlx::query_as(DOC_VERSION_INSERT_SQL)
            .bind(doc_id)
            .bind(&new.snapshot)
            .fetch_one(&mut **tx)
            .await
            .map_err(map)?;
        let invoice_id = match link::resolve(&mut **tx, ids).await? {
            Link::Unlinked => return Err(unlinked().into()),
            Link::Ambiguous => return Err(ambiguous().into()),
            Link::Linked(id) => id,
        };
        let row: Option<(i64, String, Option<i64>)> = sqlx::query_as(INVOICE_LOCK_SQL)
            .bind(invoice_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(map)?;
        let Some((_, invoice_no, linked)) = row else {
            return Err(Stop::Conflict(invoice_id));
        };
        match link::resolve(&mut **tx, ids).await? {
            Link::Unlinked => return Err(unlinked().into()),
            Link::Ambiguous => return Err(ambiguous().into()),
            Link::Linked(id) if id != invoice_id => return Err(Stop::Conflict(invoice_id)),
            Link::Linked(_) => {}
        }
        if snap_no.as_deref() != Some(invoice_no.as_str()) || linked.is_some() {
            return Err(Stop::Conflict(invoice_id));
        }
        let series_id = series::lock(tx, issuer, fy).await?;
        sqlx::query(DO_NUMBER_INSERT_SQL)
            .bind(series_id)
            .bind(n)
            .bind(rev)
            .bind(ver_id)
            .execute(&mut **tx)
            .await
            .map_err(map)?;
        // Re-touches the row locked above; takes no new lock.
        let stamped = sqlx::query(INVOICE_STAMP_SQL)
            .bind(invoice_id)
            .bind(doc_id)
            .execute(&mut **tx)
            .await;
        match stamped {
            Ok(r) if r.rows_affected() == 1 => {}
            Ok(_) => return Err(Stop::Conflict(invoice_id)),
            Err(e) if is_live_do_unique(&e) => return Err(Stop::Conflict(invoice_id)),
            Err(e) => return Err(map(e).into()),
        }
        if let Some(letter) = &new.collector {
            sqlx::query(DO_COLLECTOR_INSERT_SQL)
                .bind(doc_id)
                .bind(&letter.collector_name)
                .bind(letter.aadhaar_last4.digits())
                .bind(&letter.letter_ref)
                .execute(&mut **tx)
                .await
                .map_err(map)?;
        }
        Ok((doc_id, invoice_id))
    }

    /// The DO's stored collector (CR-086), or `None` when it has none. Reads only; no row locks.
    pub async fn collector(&self, id: DocId) -> Result<Option<DoCollector>, Error> {
        let row: Option<(String, String, String)> = sqlx::query_as(
            "SELECT collector_name, aadhaar_last4, letter_ref FROM do_collector WHERE doc_id = $1",
        )
        .bind(id.get())
        .fetch_optional(&self.pool)
        .await
        .map_err(map)?;
        let Some((name, last4, letter_ref)) = row else {
            return Ok(None);
        };
        let aadhaar_last4 = AadhaarLast4::parse(&last4)
            .map_err(|_| internal("do_collector aadhaar_last4 is malformed"))?;
        Ok(Some(DoCollector {
            name,
            aadhaar_last4,
            letter_ref,
        }))
    }
}

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

fn stale() -> Error {
    Error::new(ErrorCode::VersionStale, "DO version is stale")
}

fn not_issued() -> Error {
    Error::new(ErrorCode::SeriesConflict, "DO number to burn is not issued")
}

/// A trade's terms on `ex`; `None` for an unknown or void trade.
async fn terms<'e>(
    ex: impl PgExecutor<'e>,
    trade_id: TradeId,
) -> Result<Option<TradeTerms>, Error> {
    let row: Option<(String, String, String)> = sqlx::query_as(TRADE_TERMS_SQL)
        .bind(trade_id.get())
        .fetch_optional(ex)
        .await
        .map_err(map)?;
    Ok(row.map(|(rates, formula, tax_config)| TradeTerms {
        rates,
        formula,
        tax_config,
    }))
}

/// State of `(n, rev)` in series `series_id`, read on `conn`. Plain read, no row lock.
async fn number_state_in(
    conn: &mut PgConnection,
    series_id: i64,
    (n, rev): (i32, i16),
) -> Result<Option<NumberState>, Error> {
    let state: Option<String> = sqlx::query_scalar(NUMBER_STATE_SQL)
        .bind(series_id)
        .bind(n)
        .bind(rev)
        .fetch_optional(&mut *conn)
        .await
        .map_err(map)?;
    match state.as_deref() {
        None => Ok(None),
        Some("ISSUED") => Ok(Some(NumberState::Issued)),
        Some("BURNED") => Ok(Some(NumberState::Burned)),
        Some(_) => Err(internal("unknown do_number state")),
    }
}

/// The issuer of the one current invoice of `ids` on `conn`, the DO series issuer (CR-103).
/// `BLOCKED_DO` when unlinked or ambiguous. Plain reads, no row locks.
async fn invoice_issuer(conn: &mut PgConnection, ids: &[i64]) -> Result<i64, Error> {
    let id = match link::resolve(&mut *conn, ids).await? {
        Link::Unlinked => return Err(unlinked()),
        Link::Ambiguous => return Err(ambiguous()),
        Link::Linked(id) => id,
    };
    sqlx::query_scalar(INVOICE_ISSUER_SQL)
        .bind(id)
        .fetch_one(&mut *conn)
        .await
        .map_err(map)
}

/// The one current invoice of `ids` on `conn`: id, number and linked DO. `BLOCKED_DO` when
/// unlinked or ambiguous. Plain reads, no row locks.
async fn linked_invoice(
    conn: &mut PgConnection,
    ids: &[i64],
) -> Result<(i64, String, Option<i64>), Error> {
    let id = match link::resolve(&mut *conn, ids).await? {
        Link::Unlinked => return Err(unlinked()),
        Link::Ambiguous => return Err(ambiguous()),
        Link::Linked(id) => id,
    };
    let (invoice_no, do_id): (String, Option<i64>) = sqlx::query_as(INVOICE_READ_SQL)
        .bind(id)
        .fetch_one(&mut *conn)
        .await
        .map_err(map)?;
    Ok((id, invoice_no, do_id))
}

/// The pack txn over Postgres (CR-094): opened by `PgDoStore::open_pack` with the DO's trades
/// locked. Every read runs on it; dropping it rolls back.
pub struct PgPack {
    store: PgDoStore,
    /// `None` once rolled back for the conflict alert.
    tx: Option<Transaction<'static, Postgres>>,
    /// The locked trade ids, ascending and distinct.
    ids: Vec<i64>,
}

impl PgPack {
    fn conn(&mut self) -> Result<&mut PgConnection, Error> {
        self.tx
            .as_deref_mut()
            .ok_or_else(|| internal("pack txn is closed"))
    }
}

impl PackTxn for PgPack {
    async fn facts(&mut self, trade_ids: &[TradeId], _vault_id: VaultId) -> Result<DoFacts, Error> {
        facts::read(self.conn()?, trade_ids).await
    }

    /// Resolves the trades, reads the linked invoice's `do_id`, then that DO's current version
    /// when it covers exactly these trades. Plain reads on the pack txn, no row locks.
    async fn replay(&mut self, trade_ids: &[TradeId]) -> Result<Option<DocRef>, Error> {
        let ids = link::distinct_ids(trade_ids);
        let conn = self.conn()?;
        let Link::Linked(id) = link::resolve(&mut *conn, &ids).await? else {
            return Ok(None);
        };
        let (_, do_id): (String, Option<i64>) = sqlx::query_as(INVOICE_READ_SQL)
            .bind(id)
            .fetch_one(&mut *conn)
            .await
            .map_err(map)?;
        let Some(do_id) = do_id else {
            return Ok(None);
        };
        let version: Option<i32> = sqlx::query_scalar(REPLAY_SQL)
            .bind(do_id)
            .bind(&ids)
            .fetch_optional(&mut *conn)
            .await
            .map_err(map)?;
        Ok(version.map(|v| DocRef::new(DocId::new(do_id), Version::new(v))))
    }

    /// An invoice already linked to a DO that is not a replay rolls the pack txn back, then
    /// writes the alert.
    async fn invoice_no(&mut self, trade_ids: &[TradeId]) -> Result<Option<String>, Error> {
        let ids = link::distinct_ids(trade_ids);
        let (id, invoice_no, do_id) = linked_invoice(self.conn()?, &ids).await?;
        if do_id.is_some() {
            if let Some(tx) = self.tx.take() {
                tx.rollback().await.map_err(map)?;
            }
            return Err(self.store.alert().conflict(id, &ids).await);
        }
        Ok(Some(invoice_no))
    }

    async fn trade_terms(&mut self, trade_id: TradeId) -> Result<Option<TradeTerms>, Error> {
        terms(self.conn()?, trade_id).await
    }

    /// In the series of the locked trades' invoice issuer and today's FY (CR-103).
    async fn number_state(&mut self, number: &str) -> Result<Option<NumberState>, Error> {
        let number = series::parse_number(number)?;
        let fy = self.store.series_fy();
        let conn = self
            .tx
            .as_deref_mut()
            .ok_or_else(|| internal("pack txn is closed"))?;
        let issuer = invoice_issuer(&mut *conn, &self.ids).await?;
        let Some(series_id) = series::find(&mut *conn, issuer, &fy).await? else {
            return Ok(None);
        };
        number_state_in(conn, series_id, number).await
    }

    async fn insert(self, ctx: &WriteCtx, new: NewDo) -> Result<DocRef, Error> {
        let PgPack { store, tx, ids } = self;
        let tx = tx.ok_or_else(|| internal("pack txn is closed"))?;
        if link::distinct_ids(&new.trade_ids) != ids {
            return Err(internal("DO trades are not the locked trades"));
        }
        let (mut tx, doc_id, invoice_id) = store.write(tx, &ids, &new).await?;
        let after: String = sqlx::query_scalar(PACKED_PAYLOAD_SQL)
            .bind(DO_PACKED)
            .bind(doc_id)
            .bind(&new.number)
            .bind(invoice_id)
            .bind(&ids)
            .fetch_one(&mut *tx)
            .await
            .map_err(map)?;
        store
            .append(tx, ctx, DO_PACKED, doc_id, Version::INITIAL, after)
            .await?;
        Ok(DocRef::new(DocId::new(doc_id), Version::INITIAL))
    }
}

impl DoStore for PgDoStore {
    type Pack = PgPack;

    async fn open_pack(&self, trade_ids: &[TradeId]) -> Result<PgPack, Error> {
        let ids = link::distinct_ids(trade_ids);
        let tx = self.begin_locked(&ids).await?;
        Ok(PgPack {
            store: self.clone(),
            tx: Some(tx),
            ids,
        })
    }

    async fn trade_terms(&self, trade_id: TradeId) -> Result<Option<TradeTerms>, Error> {
        terms(&self.pool, trade_id).await
    }

    async fn invoice_no(&self, trade_ids: &[TradeId]) -> Result<Option<String>, Error> {
        let ids = link::distinct_ids(trade_ids);
        let mut conn = self.pool.acquire().await.map_err(map)?;
        let (id, invoice_no, do_id) = linked_invoice(&mut conn, &ids).await?;
        drop(conn);
        if do_id.is_some() {
            return Err(self.alert().conflict(id, &ids).await);
        }
        Ok(Some(invoice_no))
    }

    /// In the series of `doc`'s current `ISSUED` number (CR-103).
    async fn number_state(&self, doc: DocId, number: &str) -> Result<Option<NumberState>, Error> {
        let number = series::parse_number(number)?;
        let mut conn = self.pool.acquire().await.map_err(map)?;
        let series_id: Option<i64> = sqlx::query_scalar(DO_SERIES_SQL)
            .bind(doc.get())
            .fetch_optional(&mut *conn)
            .await
            .map_err(map)?;
        let Some(series_id) = series_id else {
            return Ok(None);
        };
        number_state_in(&mut conn, series_id, number).await
    }

    async fn current_do(&self, id: DocId) -> Result<Option<IssuedDo>, Error> {
        let row: Option<(i32, String, Option<i32>, Option<i16>)> = sqlx::query_as(
            "SELECT d.version, dv.snapshot::text, dn.n, dn.rev FROM doc d \
             JOIN doc_version dv ON dv.doc_id = d.id AND dv.ver = d.current_ver \
             LEFT JOIN do_number dn ON dn.doc_version_id = dv.id AND dn.state = 'ISSUED' \
             WHERE d.id = $1 AND d.kind = 'DO' AND dv.state = 'ISSUED'",
        )
        .bind(id.get())
        .fetch_optional(&self.pool)
        .await
        .map_err(map)?;
        let Some((version, snapshot, n, rev)) = row else {
            return Ok(None);
        };
        let (Some(n), Some(rev)) = (n, rev) else {
            return Err(internal("issued DO version has no do_number row"));
        };
        let revision = u32::try_from(rev).map_err(|_| internal("do_number rev is negative"))?;
        Ok(Some(IssuedDo {
            doc: DocRef::new(id, Version::new(version)),
            base_number: n.to_string(),
            revision,
            snapshot,
        }))
    }

    async fn issued_do_for_trade(&self, trade_id: TradeId) -> Result<Option<DocRef>, Error> {
        let row: Option<(i64, i32)> = sqlx::query_as(
            "SELECT d.id, d.version FROM doc d \
             JOIN doc_version dv ON dv.doc_id = d.id AND dv.ver = d.current_ver \
             WHERE d.kind = 'DO' AND dv.state IN ('ISSUED', 'SENT') \
             AND dv.snapshot -> 'trades' @> jsonb_build_array(jsonb_build_object('trade_id', $1::bigint)) \
             ORDER BY d.id DESC LIMIT 1",
        )
        .bind(trade_id.get())
        .fetch_optional(&self.pool)
        .await
        .map_err(map)?;
        Ok(row.map(|(id, version)| DocRef::new(DocId::new(id), Version::new(version))))
    }

    async fn insert_do(&self, _ctx: &WriteCtx, new: NewDo) -> Result<DocRef, Error> {
        self.prepare(&new)?;
        let ids = link::distinct_ids(&new.trade_ids);
        let tx = self.begin_locked(&ids).await?;
        let (tx, doc_id, _) = self.write(tx, &ids, &new).await?;
        tx.commit().await.map_err(map)?;
        Ok(DocRef::new(DocId::new(doc_id), Version::INITIAL))
    }

    async fn reissue_do(&self, ctx: &WriteCtx, re: Reissue) -> Result<DocRef, Error> {
        let (burned_n, burned_rev) = series::parse_number(&re.burned)?;
        let (n, rev) = series::parse_number(&re.number)?;
        let next = re
            .doc
            .version
            .get()
            .checked_add(1)
            .ok_or_else(|| internal("doc version overflow"))?;
        let id = re.doc.id.get();

        let mut tx = self.begin().await?;
        let doc: Option<(i32, i32)> = sqlx::query_as(
            "SELECT version, current_ver FROM doc WHERE id = $1 AND kind = 'DO' FOR UPDATE",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map)?;
        let Some((version, current_ver)) = doc else {
            return Err(Error::new(ErrorCode::NotFound, "no DO with this id"));
        };
        if version != re.doc.version.get() {
            return Err(stale());
        }
        let new_ver = current_ver
            .checked_add(1)
            .ok_or_else(|| internal("doc current_ver overflow"))?;
        let cur: Option<(i64, String)> = sqlx::query_as(
            "SELECT id, state FROM doc_version WHERE doc_id = $1 AND ver = $2 FOR UPDATE",
        )
        .bind(id)
        .bind(current_ver)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map)?;
        let Some((cur_id, state)) = cur else {
            return Err(internal("DO current version row is missing"));
        };
        if state != "ISSUED" {
            return Err(stale());
        }
        // The series of the number being burned (CR-103), not Settings or today's FY.
        let burned_series: Option<i64> = sqlx::query_scalar(VERSION_SERIES_SQL)
            .bind(cur_id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(map)?;
        let Some(burned_series) = burned_series else {
            return Err(not_issued());
        };
        sqlx::query(
            "UPDATE doc_version SET state = 'SUPERSEDED', version = version + 1, updated_at = now() \
             WHERE id = $1",
        )
        .bind(cur_id)
        .execute(&mut *tx)
        .await
        .map_err(map)?;
        let ver_id: i64 = sqlx::query_scalar(
            "INSERT INTO doc_version \
             (doc_id, ver, asset_sha256, state, template_ver, snapshot, supersedes_ver) \
             SELECT doc_id, $2, asset_sha256, 'ISSUED', template_ver, $3::jsonb, ver \
             FROM doc_version WHERE id = $1 RETURNING id",
        )
        .bind(cur_id)
        .bind(new_ver)
        .bind(&re.snapshot)
        .fetch_one(&mut *tx)
        .await
        .map_err(map)?;
        let series_id = series::lock_by_id(&mut tx, burned_series).await?;
        let burned = sqlx::query(
            "UPDATE do_number SET state = 'BURNED' \
             WHERE series_id = $1 AND n = $2 AND rev = $3 AND state = 'ISSUED'",
        )
        .bind(series_id)
        .bind(burned_n)
        .bind(burned_rev)
        .execute(&mut *tx)
        .await
        .map_err(map)?;
        if burned.rows_affected() == 0 {
            return Err(not_issued());
        }
        sqlx::query(
            "INSERT INTO do_number (series_id, n, rev, state, doc_version_id) \
             VALUES ($1, $2, $3, 'ISSUED', $4)",
        )
        .bind(series_id)
        .bind(n)
        .bind(rev)
        .bind(ver_id)
        .execute(&mut *tx)
        .await
        .map_err(map)?;
        // `doc` is already locked FOR UPDATE above; this takes no new lock.
        sqlx::query(
            "UPDATE doc SET number = $2, current_ver = $3, version = version + 1, updated_at = now() \
             WHERE id = $1",
        )
        .bind(id)
        .bind(&re.number)
        .bind(new_ver)
        .execute(&mut *tx)
        .await
        .map_err(map)?;
        let after: String = sqlx::query_scalar(REISSUED_PAYLOAD_SQL)
            .bind(DO_REISSUED)
            .bind(id)
            .bind(&re.number)
            .bind(&re.burned)
            .fetch_one(&mut *tx)
            .await
            .map_err(map)?;
        self.append(tx, ctx, DO_REISSUED, id, Version::new(next), after)
            .await?;
        Ok(DocRef::new(re.doc.id, Version::new(next)))
    }
}

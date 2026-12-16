#![cfg(feature = "postgres")]
//! CR-051 M38 Postgres stores (`PgNoteStore`, `PgSettleStore`) and the `TradeCutter` adapter
//! against the `compose.test.yml` `db` profile (contracts/sql/0200_note.sql, 0207, 0214). Each DB
//! test builds a fresh schema and drops it at the end; without `TOOLAAH_TEST_DB_URL` it prints
//! `SKIP pg` and returns. Seed rows are plain bound-parameter `INSERT`s. The `TradeCutter` tests
//! use a test `CutStore` and no database.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on helpers returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

#[path = "../../toolaah-db/tests/support/require_pg.rs"]
mod require_pg;

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bumpalo::Bump;
use sqlx::postgres::{PgArguments, PgConnectOptions, PgPoolOptions};
use sqlx::query::Query;
use sqlx::{AssertSqlSafe, Connection, PgConnection, PgPool, Postgres, Row, Transaction};
use toolaah_ledger::append::event_hash_v1;
use toolaah_notes::note::{
    IssueRequest, Issued, NoteRecord, NoteStore, Notes, NumberRef, SeriesRow,
};
use toolaah_notes::settle::{
    AskState, ChainedEvent, ClaimRow, ClaimState, Confirmed, CutAsk, Cutter, DeliveryPost, Hash32,
    Head, Settle, SettleConfig, SettlePorts, SettleStore, TradeRow,
};
use toolaah_notes::store::{PgNoteStore, PgSettleStore, TradeCutter, ledger_event_hash};
use toolaah_ports::{
    Clock, Db, Error, ErrorCode, IstDate, Mono, NewEvent, Note, NoteDirection, NoteFilter, NoteId,
    NoteKind, NoteStatus, Param, ParseMethod, ParseStamp, Setting, Settings, Settlement,
    SettlementId, Source, Tx, UtcTime, WriteCtx,
};
use toolaah_trade::cut_qty::{CutSnapshot, CutStore};
use toolaah_types::{
    AllocationId, AskId, EventSeq, IssuerId, Money, PartyId, Qty, TradeId, Version,
};

// ---------------------------------------------------------------- harness

/// A fresh schema on the test database with the M38 tables applied, and a pool on it.
struct TestDb {
    pool: PgPool,
    base: PgConnectOptions,
    schema: String,
}

impl TestDb {
    /// Closes the pool and drops the schema.
    async fn drop_schema(self) {
        self.pool.close().await;
        let mut c = PgConnection::connect_with(&self.base).await.unwrap();
        sqlx::raw_sql(AssertSqlSafe(format!(
            "DROP SCHEMA IF EXISTS {} CASCADE",
            self.schema
        )))
        .execute(&mut c)
        .await
        .unwrap();
    }

    async fn tx(&self) -> Box<dyn Tx> {
        Box::new(PgTestTx {
            tx: self.pool.begin().await.unwrap(),
            failed: false,
        })
    }

    async fn count(&self, sql: &'static str) -> i64 {
        sqlx::query_scalar(sql).fetch_one(&self.pool).await.unwrap()
    }

    async fn text(&self, sql: &'static str, id: i64) -> Option<String> {
        sqlx::query_scalar(sql)
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}

/// The `contracts/sql` files the M38 tables need, in numeric order. 0014 and 0110 create roles
/// and grants the test user cannot; no other file adds a table or column these stores use.
/// 0207 adds `outbox.ask_id` (`ask_insert`, CR-165); it needs 0013, 0203 and 0204 before it.
const SQL_FILES: [&str; 14] = [
    "0001_unit_commodity.sql",
    "0002_party.sql",
    "0003_trade_stock_alloc.sql",
    "0004_docs_vaults_templates.sql",
    "0005_ask.sql",
    "0010_event_ledger.sql",
    "0011_msg_claim.sql",
    "0012_outbox.sql",
    "0013_setting_metric.sql",
    "0200_note.sql",
    "0203_outbox_gate.sql",
    "0204_booking_post.sql",
    "0207_dest_jid_banner.sql",
    "0214_note_settlement_nullable.sql",
];

/// 0014's role step for the two roles 0204 grants to; a role that exists is left as it is.
const ROLES: &str = "do $$ begin \
     if not exists (select from pg_roles where rolname = 'toolaah_app') then \
     create role toolaah_app login; end if; \
     if not exists (select from pg_roles where rolname = 'toolaah_ro') then \
     create role toolaah_ro login; end if; end $$";

/// Serialises [`ROLES`] with the other test harnesses that apply 0014: roles are cluster-wide,
/// so two first runs on a fresh cluster could both try to create the same role.
const ROLE_LOCK: &str = "select pg_advisory_lock(hashtext('toolaah_rsc_apply'))";
const ROLE_UNLOCK: &str = "select pg_advisory_unlock(hashtext('toolaah_rsc_apply'))";

/// `TOOLAAH_TEST_DB_URL` (test code only), a new schema `cr051_{name}_{pid}`, then
/// [`SQL_FILES`]; `None` (after printing `SKIP pg`) when the variable is unset. Copies the
/// U2.00a `test_db` (crates/toolaah-party/tests/pg/main.rs).
async fn test_db(name: &str) -> Option<TestDb> {
    let Some(url) = std::env::var("TOOLAAH_TEST_DB_URL")
        .ok()
        .filter(|u| !u.is_empty())
    else {
        require_pg::skip("SKIP pg: TOOLAAH_TEST_DB_URL unset");
        return None;
    };
    let schema = format!("cr051_{name}_{}", std::process::id());
    let base = PgConnectOptions::from_str(&url).unwrap();
    let mut c = PgConnection::connect_with(&base).await.unwrap();
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}"
    )))
    .execute(&mut c)
    .await
    .unwrap();
    for sql in [ROLE_LOCK, ROLES, ROLE_UNLOCK] {
        sqlx::raw_sql(sql).execute(&mut c).await.unwrap();
    }
    let opts = base.clone().options([("search_path", schema.as_str())]);
    let mut c = PgConnection::connect_with(&opts).await.unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
    for f in SQL_FILES {
        let sql = std::fs::read_to_string(dir.join(f)).unwrap();
        sqlx::raw_sql(AssertSqlSafe(sql))
            .execute(&mut c)
            .await
            .unwrap();
    }
    let pool = PgPoolOptions::new()
        .max_connections(4)
        .connect_with(opts)
        .await
        .unwrap();
    Some(TestDb { pool, base, schema })
}

/// The `Tx` port over a sqlx transaction; binds `Param` and maps errors as `toolaah-db` `PgTx`
/// does, and never runs a statement after one failed.
struct PgTestTx {
    tx: Transaction<'static, Postgres>,
    failed: bool,
}

fn bind<'q>(
    mut q: Query<'q, Postgres, PgArguments>,
    params: &[Param],
) -> Query<'q, Postgres, PgArguments> {
    for p in params {
        q = match *p {
            Param::I64(v) => q.bind(v),
            Param::Text(ref v) => q.bind(v.as_ref()),
            Param::Bool(v) => q.bind(v),
        };
    }
    q
}

fn map_db(e: sqlx::Error) -> Error {
    let code = match &e {
        sqlx::Error::PoolTimedOut => ErrorCode::Busy,
        sqlx::Error::Database(db) => match db.code().as_deref() {
            Some("40P01" | "40001") => ErrorCode::RetryExhausted,
            Some("55P03") => ErrorCode::Busy,
            _ => ErrorCode::Internal,
        },
        _ => ErrorCode::Internal,
    };
    Error::new(code, format!("db: {e}"))
}

impl PgTestTx {
    fn usable(&self) -> Result<(), Error> {
        if self.failed {
            return Err(Error::new(ErrorCode::Internal, "txn had a statement error"));
        }
        Ok(())
    }
}

#[async_trait]
impl Tx for PgTestTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.usable()?;
        self.tx.commit().await.map_err(map_db)
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        self.usable()?;
        match bind(sqlx::query(sql), params).execute(&mut *self.tx).await {
            Ok(done) => Ok(done.rows_affected()),
            Err(e) => {
                self.failed = true;
                Err(map_db(e))
            }
        }
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        self.usable()?;
        let row = match bind(sqlx::query(sql), params)
            .fetch_optional(&mut *self.tx)
            .await
        {
            Ok(row) => row,
            Err(e) => {
                self.failed = true;
                return Err(map_db(e));
            }
        };
        match row {
            Some(row) => row.try_get::<i64, _>(0).map(Some).map_err(|e| {
                self.failed = true;
                map_db(e)
            }),
            None => Ok(None),
        }
    }
}

/// `Db` over the test pool: each `tx()` is a [`PgTestTx`].
struct PgTestDb {
    pool: PgPool,
}

#[async_trait]
impl Db for PgTestDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        Ok(Box::new(PgTestTx {
            tx: self.pool.begin().await.map_err(map_db)?,
            failed: false,
        }))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// Settings snapshot; a missing key is `NOT_FOUND`; `set` is refused.
struct TestSettings {
    values: HashMap<String, String>,
}

#[async_trait]
impl Settings for TestSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        self.values
            .get(key)
            .map(|v| Setting::new(key, Version::INITIAL, v.clone()))
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "no such setting"))
    }

    async fn set(
        &self,
        _ctx: &WriteCtx,
        _key: &str,
        _expected: Version,
        _value: String,
    ) -> Result<Setting, Error> {
        Err(Error::new(ErrorCode::Internal, "no settings writes"))
    }
}

/// Fixed wall clock.
struct TestClock {
    now: UtcTime,
}

impl Clock for TestClock {
    fn now_utc(&self) -> UtcTime {
        self.now
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now)
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}

/// Deterministic stand-in for the ledger hash rule.
fn test_hash(prev: &Hash32, seq: EventSeq, event: &NewEvent) -> Result<Hash32, Error> {
    let mut h = *prev;
    for (i, b) in seq
        .get()
        .to_be_bytes()
        .iter()
        .chain(event.action.as_bytes())
        .enumerate()
    {
        h[i % 32] = h[i % 32].rotate_left(3) ^ b;
    }
    Ok(h)
}

/// Returns a fixed qty left and writes nothing (the M09 SQL is not in M38).
struct LeftCutter(Qty);

impl Cutter for LeftCutter {
    async fn cut(&self, _tx: &mut Box<dyn Tx>, _trade: TradeId, _qty: Qty) -> Result<Qty, Error> {
        Ok(self.0)
    }
}

// ---------------------------------------------------------------- seeds

/// 2026-11-10 11:30 IST (FY 26-27).
const NOV_10: i64 = 1_794_290_400_000_000;
const FY: &str = "26-27";
const NASTY: &str = "x'); DROP TABLE note; -- \"q\" ;'";

const fn kg(n: i64) -> Qty {
    Qty::from_e4(n * 10_000)
}

const fn rs(n: i64) -> Money {
    Money::from_paise(n * 100)
}

/// The rows every note or settle needs: issuer, party, commodity.
struct Base {
    issuer: IssuerId,
    party: PartyId,
    commodity: i64,
}

async fn seed_base(db: &TestDb) -> Base {
    // 0001 seeds the `kg` unit and the `silver` commodity.
    let commodity: i64 = sqlx::query_scalar("SELECT id FROM commodity WHERE code = $1")
        .bind("silver")
        .fetch_one(&db.pool)
        .await
        .unwrap();
    let le: i64 =
        sqlx::query_scalar("INSERT INTO legal_entity (name, gstin) VALUES ($1, $2) RETURNING id")
            .bind("Party LE")
            .bind("27AAAAA0000A1Z5")
            .fetch_one(&db.pool)
            .await
            .unwrap();
    let party: i64 = sqlx::query_scalar(
        "INSERT INTO party (code, display_name, legal_entity_id) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind("P1")
    .bind("P1 Ltd")
    .bind(le)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    let issuer = seed_issuer(db).await;
    Base {
        issuer,
        party: PartyId::new(party),
        commodity,
    }
}

async fn seed_issuer(db: &TestDb) -> IssuerId {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO issuer (legal_co, gstin, fy_series) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind("LKS")
    .bind("27BBBBB0000B1Z5")
    .bind(FY)
    .fetch_one(&db.pool)
    .await
    .unwrap();
    IssuerId::new(id)
}

/// A sell trade of `qty`, serial `serial`, at version 3 with the given price columns.
async fn seed_trade(
    db: &TestDb,
    b: &Base,
    serial: i32,
    qty: Qty,
    mcx: Option<i64>,
    premium: Option<i64>,
) -> TradeId {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, commodity_id, qty, \
         premium_paise, mcx_paise, tax_profile, price_state, serial, ref, source, trade_day, version) \
         VALUES ('sell', 'BOOK', 'FIXED_MCX', $1, $2, $3, $4, $5, '{}'::jsonb, 'OPEN_PRICED', $6, $7, \
         'ui', '2026-11-10'::date, 3) RETURNING id",
    )
    .bind(b.party.get())
    .bind(b.commodity)
    .bind(qty.e4())
    .bind(premium)
    .bind(mcx)
    .bind(serial)
    .bind(format!("REF-{serial}"))
    .fetch_one(&db.pool)
    .await
    .unwrap();
    TradeId::new(id)
}

/// A raw OPEN ask of `kind` with an empty payload.
async fn seed_ask(db: &TestDb, q_no: &str, kind: &str) -> AskId {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO ask (q_no, kind, chat_jid, payload, state) VALUES ($1, $2, $3, '{}'::jsonb, \
         'OPEN') RETURNING id",
    )
    .bind(q_no)
    .bind(kind)
    .bind("bullion@g.us")
    .fetch_one(&db.pool)
    .await
    .unwrap();
    AskId::new(id)
}

async fn seed_claim(db: &TestDb, key: &str, state: &str, attempt: i32) {
    sqlx::query(
        "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until) VALUES ($1, $2, \
         $3, 1, now() + interval '60 seconds')",
    )
    .bind(key)
    .bind(state)
    .bind(attempt)
    .execute(&db.pool)
    .await
    .unwrap();
}

fn cut_ask(trade: TradeId, party: PartyId) -> CutAsk {
    CutAsk {
        trade,
        trade_version: Version::new(3),
        party,
        booking_serial: 42,
        qty: kg(35),
        sell_net: rs(153_752),
        sqoff_mcx: Some(rs(152_000)),
        cut_msg_id: Some("cut-msg-1".to_owned()),
        cut_sender: "919800000001@s.whatsapp.net".to_owned(),
        chat_jid: "bullion@g.us".to_owned(),
    }
}

fn settlement(trade: TradeId, ask: AskId, key: &[u8], cut_msg_id: Option<String>) -> Settlement {
    Settlement {
        id: SettlementId::new(0),
        trade_id: trade,
        ask_id: ask,
        cut_msg_id,
        qty: kg(35),
        sell_net: rs(153_752),
        buyback_net: rs(152_739),
        diff_per_kg: rs(1_013),
        sqoff_mcx: rs(152_000),
        amount_rupee: 35_455,
        trade_version: Version::new(3),
        settle_dup_key: key.to_vec(),
        dup_ord: 0,
        today_ist: IstDate {
            year: 2026,
            month: 11,
            day: 10,
        },
        at: UtcTime::from_unix_micros(NOV_10 + 123_456),
    }
}

/// A DN record: 12.3456 kg x 1013.37/kg = 12510.660672 rupees, round-off +34 paise.
fn record(b: &Base, settlement: Option<SettlementId>, reason: Option<String>) -> NoteRecord {
    NoteRecord {
        note: Note {
            id: NoteId::new(0),
            issuer: b.issuer,
            fy: FY.to_owned(),
            settlement_id: settlement,
            version: Version::INITIAL,
            supersedes: None,
            reverses: None,
            note_date: IstDate {
                year: 2026,
                month: 11,
                day: 10,
            },
            kind: NoteKind::Dn,
            party: b.party,
            booking_serial: 42,
            reason,
            qty: Qty::from_e4(123_456),
            booked_mcx: rs(153_752),
            sqoff_mcx: Money::from_paise(15_273_863),
            diff_per_kg: Money::from_paise(101_337),
            amount_rupee: 12_511,
            direction: NoteDirection::Receivable,
            source: Source::Wa,
            note_number: Some(format!("DN/{FY}/1")),
            status: NoteStatus::Issued,
        },
        round_off: Money::from_paise(34),
    }
}

fn notes_svc(db: &TestDb, b: &Base) -> Notes<PgNoteStore> {
    let mut values = HashMap::new();
    values.insert("default_issuer".to_owned(), b.issuer.get().to_string());
    Notes::new(
        Arc::new(PgTestDb {
            pool: db.pool.clone(),
        }),
        Arc::new(TestSettings { values }),
        Arc::new(TestClock {
            now: UtcTime::from_unix_micros(NOV_10),
        }),
        PgNoteStore::new(db.pool.clone()),
    )
}

/// Inserts `record` with a `note_number` row in its own committed txn.
async fn insert_note(db: &TestDb, rec: &NoteRecord, series: i64, n: i32) -> NoteId {
    let store = PgNoteStore::new(db.pool.clone());
    let mut tx = db.tx().await;
    let id = store.note_insert(&mut tx, rec).await.unwrap();
    let number = NumberRef {
        series_id: series,
        n,
        rev: 0,
    };
    store.number_insert(&mut tx, number, id).await.unwrap();
    tx.commit().await.unwrap();
    id
}

async fn series(db: &TestDb, b: &Base, kind: NoteKind) -> SeriesRow {
    let store = PgNoteStore::new(db.pool.clone());
    let mut tx = db.tx().await;
    let row = store
        .series_lock(&mut tx, b.issuer, kind, FY, 1)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    row
}

/// Inserts a settlement in its own committed txn.
async fn insert_settlement(db: &TestDb, s: &Settlement) -> SettlementId {
    let store = PgSettleStore::new(db.pool.clone());
    let mut tx = db.tx().await;
    let id = store.settlement_insert(&mut tx, s).await.unwrap();
    tx.commit().await.unwrap();
    id
}

fn event(action: &str, at: i64) -> NewEvent {
    NewEvent::new(
        UtcTime::from_unix_micros(at),
        "919800000002@s.whatsapp.net",
        Source::Wa,
        action,
        "settlement",
        "7",
        Version::INITIAL,
    )
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------- NoteStore

#[tokio::test]
async fn invoice_issuer_is_none_without_an_invoice_table() {
    let Some(db) = test_db("invoice_issuer").await else {
        return;
    };
    let store = PgNoteStore::new(db.pool.clone());
    let mut tx = db.tx().await;
    let got = store
        .invoice_issuer(&mut tx, TradeId::new(1))
        .await
        .unwrap();
    assert_eq!(got, None);
    // No statement ran, so the txn is still usable.
    tx.commit().await.unwrap();
    db.drop_schema().await;
}

#[tokio::test]
async fn series_lock_seeds_on_create_and_never_reseeds() {
    let Some(db) = test_db("series_lock").await else {
        return;
    };
    let b = seed_base(&db).await;
    let store = PgNoteStore::new(db.pool.clone());
    let mut tx = db.tx().await;
    let first = store
        .series_lock(&mut tx, b.issuer, NoteKind::Cn, FY, 41)
        .await
        .unwrap();
    assert_eq!(first.next_no, 41);
    tx.commit().await.unwrap();

    let mut tx = db.tx().await;
    let again = store
        .series_lock(&mut tx, b.issuer, NoteKind::Cn, FY, 7)
        .await
        .unwrap();
    assert_eq!(again, first, "an existing row is not reseeded");
    let dn = store
        .series_lock(&mut tx, b.issuer, NoteKind::Dn, FY, 3)
        .await
        .unwrap();
    assert_ne!(dn.id, first.id, "CN and DN are separate series");
    assert_eq!(dn.next_no, 3);
    tx.commit().await.unwrap();
    assert_eq!(
        db.count("SELECT count(*) FROM series WHERE kind IN ('CN', 'DN')")
            .await,
        2
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn series_advance_moves_next_no_and_conflict_is_2007() {
    let Some(db) = test_db("series_advance").await else {
        return;
    };
    let b = seed_base(&db).await;
    let store = PgNoteStore::new(db.pool.clone());
    let s = series(&db, &b, NoteKind::Dn).await;
    let mut tx = db.tx().await;
    store
        .series_advance(&mut tx, s.id, s.next_no)
        .await
        .unwrap();
    let err = store
        .series_advance(&mut tx, s.id, s.next_no)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::SeriesConflict);
    tx.commit().await.unwrap();
    assert_eq!(series(&db, &b, NoteKind::Dn).await.next_no, s.next_no + 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn note_insert_binds_null_for_none_and_note_get_reads_it_back() {
    let Some(db) = test_db("note_insert").await else {
        return;
    };
    let b = seed_base(&db).await;
    let store = PgNoteStore::new(db.pool.clone());
    let mut rec = record(&b, None, None);
    let mut tx = db.tx().await;
    let id = store.note_insert(&mut tx, &rec).await.unwrap();
    tx.commit().await.unwrap();
    rec.note.id = id;
    assert_eq!(
        db.count("SELECT count(*) FROM note WHERE settlement_id IS NULL AND reason IS NULL")
            .await,
        1
    );
    assert_eq!(
        db.count(
            "SELECT count(*) FROM note WHERE supersedes_note_id IS NULL AND reverses_note_id IS NULL \
             AND note_date = '2026-11-10'::date AND kind = 'DN' AND direction = 'RECEIVABLE' \
             AND source = 'wa' AND status = 'ISSUED' AND version = 1"
        )
        .await,
        1
    );
    let got = store.note_get(id).await.unwrap().unwrap();
    assert_eq!(got, rec);
    assert_eq!(
        store.note_get(NoteId::new(id.get() + 99)).await.unwrap(),
        None
    );

    // A CANCELLED row with no number and both links set.
    let mut cancelled = record(&b, None, Some("why".to_owned()));
    cancelled.note.status = NoteStatus::Cancelled;
    cancelled.note.note_number = None;
    cancelled.note.supersedes = Some(id);
    cancelled.note.reverses = Some(id);
    cancelled.note.kind = NoteKind::Cn;
    cancelled.note.direction = NoteDirection::Payable;
    cancelled.note.source = Source::Ui;
    cancelled.note.amount_rupee = -12_511;
    cancelled.note.diff_per_kg = Money::from_paise(-101_337);
    cancelled.round_off = Money::from_paise(-34);
    let mut tx = db.tx().await;
    let cid = store.note_insert(&mut tx, &cancelled).await.unwrap();
    tx.commit().await.unwrap();
    cancelled.note.id = cid;
    assert_eq!(store.note_get(cid).await.unwrap().unwrap(), cancelled);
    db.drop_schema().await;
}

#[tokio::test]
async fn number_insert_duplicate_is_2007_and_the_txn_still_commits() {
    let Some(db) = test_db("number_insert").await else {
        return;
    };
    let b = seed_base(&db).await;
    let store = PgNoteStore::new(db.pool.clone());
    let s = series(&db, &b, NoteKind::Dn).await;
    let mut tx = db.tx().await;
    let id = store
        .note_insert(&mut tx, &record(&b, None, None))
        .await
        .unwrap();
    let number = NumberRef {
        series_id: s.id,
        n: 1,
        rev: 0,
    };
    store.number_insert(&mut tx, number, id).await.unwrap();
    let err = store.number_insert(&mut tx, number, id).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::SeriesConflict);
    tx.commit().await.unwrap();
    assert_eq!(
        db.count("SELECT count(*) FROM note_number WHERE state = 'ISSUED'")
            .await,
        1
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn note_lock_holds_the_row_and_reads_its_number() {
    let Some(db) = test_db("note_lock").await else {
        return;
    };
    let b = seed_base(&db).await;
    let store = PgNoteStore::new(db.pool.clone());
    let s = series(&db, &b, NoteKind::Dn).await;
    let mut rec = record(&b, None, Some("lock me".to_owned()));
    rec.note.id = insert_note(&db, &rec, s.id, 5).await;

    let mut tx = db.tx().await;
    let locked = store
        .note_lock(&mut tx, rec.note.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(locked.record, rec);
    assert_eq!(
        locked.number,
        Some(NumberRef {
            series_id: s.id,
            n: 5,
            rev: 0
        })
    );
    // A second session cannot take the row while the lock is held.
    let mut other = PgConnection::connect_with(
        &db.base
            .clone()
            .options([("search_path", db.schema.as_str())]),
    )
    .await
    .unwrap();
    let err = sqlx::query("SELECT id FROM note WHERE id = $1 FOR UPDATE NOWAIT")
        .bind(rec.note.id.get())
        .fetch_optional(&mut other)
        .await
        .unwrap_err();
    let code = match &err {
        sqlx::Error::Database(d) => d.code().map(|c| c.into_owned()),
        _ => None,
    };
    assert_eq!(code.as_deref(), Some("55P03"), "{err:?}");
    let missing = store
        .note_lock(&mut tx, NoteId::new(rec.note.id.get() + 99))
        .await
        .unwrap();
    assert_eq!(missing, None);
    tx.commit().await.unwrap();
    // After COMMIT the row is free again.
    sqlx::query("SELECT id FROM note WHERE id = $1 FOR UPDATE NOWAIT")
        .bind(rec.note.id.get())
        .fetch_optional(&mut other)
        .await
        .unwrap();
    other.close().await.unwrap();
    db.drop_schema().await;
}

#[tokio::test]
async fn note_supersede_returns_1_then_0() {
    let Some(db) = test_db("note_supersede").await else {
        return;
    };
    let b = seed_base(&db).await;
    let store = PgNoteStore::new(db.pool.clone());
    let s = series(&db, &b, NoteKind::Dn).await;
    let id = insert_note(&db, &record(&b, None, None), s.id, 1).await;
    let mut tx = db.tx().await;
    assert_eq!(store.note_supersede(&mut tx, id).await.unwrap(), 1);
    assert_eq!(store.note_supersede(&mut tx, id).await.unwrap(), 0);
    tx.commit().await.unwrap();
    let got = store.note_get(id).await.unwrap().unwrap();
    assert_eq!(got.note.status, NoteStatus::Superseded);
    assert_eq!(got.note.version, Version::new(2));
    db.drop_schema().await;
}

#[tokio::test]
async fn max_rev_and_burn_count_rows() {
    let Some(db) = test_db("max_rev_burn").await else {
        return;
    };
    let b = seed_base(&db).await;
    let store = PgNoteStore::new(db.pool.clone());
    let s = series(&db, &b, NoteKind::Dn).await;
    let mut tx = db.tx().await;
    for rev in 0..3_i16 {
        let id = store
            .note_insert(&mut tx, &record(&b, None, None))
            .await
            .unwrap();
        let number = NumberRef {
            series_id: s.id,
            n: 9,
            rev,
        };
        store.number_insert(&mut tx, number, id).await.unwrap();
    }
    assert_eq!(store.max_rev(&mut tx, s.id, 9).await.unwrap(), 2);
    assert_eq!(store.burn(&mut tx, s.id, 9).await.unwrap(), 3);
    assert_eq!(store.burn(&mut tx, s.id, 10).await.unwrap(), 0);
    tx.commit().await.unwrap();
    assert_eq!(
        db.count("SELECT count(*) FROM note_number WHERE state = 'BURNED'")
            .await,
        3
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn note_list_filters_by_kind_issuer_and_fy() {
    let Some(db) = test_db("note_list").await else {
        return;
    };
    let b = seed_base(&db).await;
    let other_issuer = seed_issuer(&db).await;
    let store = PgNoteStore::new(db.pool.clone());
    let mut ids = Vec::new();
    for (issuer, kind, fy) in [
        (b.issuer, NoteKind::Dn, FY),
        (b.issuer, NoteKind::Cn, FY),
        (other_issuer, NoteKind::Dn, FY),
        (b.issuer, NoteKind::Dn, "25-26"),
    ] {
        let mut rec = record(&b, None, None);
        rec.note.issuer = issuer;
        rec.note.kind = kind;
        rec.note.fy = fy.to_owned();
        let mut tx = db.tx().await;
        ids.push(store.note_insert(&mut tx, &rec).await.unwrap());
        tx.commit().await.unwrap();
    }
    let list = |f: NoteFilter| {
        let store = store.clone();
        async move {
            store
                .note_list(&f)
                .await
                .unwrap()
                .into_iter()
                .map(|r| r.note.id)
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(list(NoteFilter::default()).await, ids);
    assert_eq!(
        list(NoteFilter {
            kind: Some(NoteKind::Cn),
            ..NoteFilter::default()
        })
        .await,
        vec![ids[1]]
    );
    assert_eq!(
        list(NoteFilter {
            issuer: Some(other_issuer),
            ..NoteFilter::default()
        })
        .await,
        vec![ids[2]]
    );
    assert_eq!(
        list(NoteFilter {
            fy: Some("25-26".to_owned()),
            ..NoteFilter::default()
        })
        .await,
        vec![ids[3]]
    );
    assert_eq!(
        list(NoteFilter {
            kind: Some(NoteKind::Dn),
            issuer: Some(b.issuer),
            fy: Some(FY.to_owned()),
        })
        .await,
        vec![ids[0]]
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn round_off_read_equals_the_issue_round_off() {
    let Some(db) = test_db("round_off").await else {
        return;
    };
    let b = seed_base(&db).await;
    let notes = notes_svc(&db, &b);
    let store = PgNoteStore::new(db.pool.clone());
    for (qty, diff) in [
        (123_456_i64, 101_337_i64),
        (350_000, -101_300),
        (12_345, -6_789),
    ] {
        let exact = i128::from(qty) * i128::from(diff) / 10_000;
        let req = IssueRequest {
            settlement_id: None,
            trade: TradeId::new(1),
            party: b.party,
            booking_serial: 42,
            reason: None,
            qty: Qty::from_e4(qty),
            booked_mcx: rs(153_752),
            sqoff_mcx: Money::from_paise(15_375_200 - diff),
            diff_per_kg: Money::from_paise(diff),
            amount: Money::from_paise(i64::try_from(exact).unwrap()),
            source: Source::Wa,
        };
        let mut tx = db.tx().await;
        let Issued::Note(issued) = notes.issue(&mut tx, &req).await.unwrap() else {
            panic!("expected a note for {qty} x {diff}");
        };
        tx.commit().await.unwrap();
        let read = store.note_get(issued.note.id).await.unwrap().unwrap();
        assert_eq!(read.round_off, issued.round_off, "{qty} x {diff}");
        assert_eq!(read, *issued);
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn notes_issue_edit_cancel_on_pg_note_store() {
    let Some(db) = test_db("notes_flow").await else {
        return;
    };
    let b = seed_base(&db).await;
    let notes = notes_svc(&db, &b);
    let req = IssueRequest {
        settlement_id: None,
        trade: TradeId::new(1),
        party: b.party,
        booking_serial: 42,
        reason: Some("first".to_owned()),
        qty: kg(35),
        booked_mcx: rs(153_752),
        sqoff_mcx: rs(152_739),
        diff_per_kg: rs(1_013),
        amount: Money::from_paise(3_545_500),
        source: Source::Ui,
    };
    let mut tx = db.tx().await;
    let Issued::Note(issued) = notes.issue(&mut tx, &req).await.unwrap() else {
        panic!("expected a note");
    };
    tx.commit().await.unwrap();
    assert_eq!(issued.note.note_number.as_deref(), Some("DN/26-27/1"));

    let mut tx = db.tx().await;
    let edited = notes
        .edit_in(
            &mut tx,
            issued.note.id,
            Version::INITIAL,
            Some("edited".to_owned()),
        )
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(edited.note.note_number.as_deref(), Some("DN/26-27/1-R1"));
    assert_eq!(edited.note.supersedes, Some(issued.note.id));

    let mut tx = db.tx().await;
    let reversal = notes
        .cancel_in(&mut tx, edited.note.id, Version::INITIAL)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(reversal.note.status, NoteStatus::Cancelled);
    assert_eq!(reversal.note.reverses, Some(edited.note.id));

    assert_eq!(
        db.count("SELECT count(*) FROM note WHERE status = 'SUPERSEDED'")
            .await,
        2
    );
    assert_eq!(
        db.count("SELECT count(*) FROM note WHERE status = 'CANCELLED' AND note_number IS NULL")
            .await,
        1
    );
    assert_eq!(
        db.count("SELECT count(*) FROM note_number WHERE state = 'BURNED'")
            .await,
        2
    );
    assert_eq!(
        db.count("SELECT count(*) FROM series WHERE kind = 'DN' AND next_no = 2")
            .await,
        1
    );
    db.drop_schema().await;
}

// ---------------------------------------------------------------- SettleStore

#[tokio::test]
async fn ask_insert_then_ask_get_round_trips() {
    let Some(db) = test_db("ask_round_trip").await else {
        return;
    };
    let b = seed_base(&db).await;
    let trade = seed_trade(&db, &b, 42, kg(35), Some(15_300_000), Some(75_200)).await;
    let store = PgSettleStore::new(db.pool.clone());
    let with = cut_ask(trade, b.party);
    let mut without = cut_ask(trade, b.party);
    without.sqoff_mcx = None;
    without.cut_msg_id = None;
    let mut tx = db.tx().await;
    let a = store.ask_insert(&mut tx, "Q-001", &with).await.unwrap();
    let c = store.ask_insert(&mut tx, "Q-002", &without).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(store.ask_get(a).await.unwrap(), Some(with));
    assert_eq!(store.ask_get(c).await.unwrap(), Some(without));
    assert_eq!(
        db.count(
            "SELECT count(*) FROM ask WHERE kind = 'settle_prem' AND state = 'OPEN' \
             AND chat_jid = 'bullion@g.us'"
        )
        .await,
        2
    );
    // Another kind, a missing ask and a malformed payload.
    let other = seed_ask(&db, "Q-003", "alias").await;
    assert_eq!(store.ask_get(other).await.unwrap(), None);
    assert_eq!(store.ask_get(AskId::new(c.get() + 99)).await.unwrap(), None);
    let bad = seed_ask(&db, "Q-004", "settle_prem").await;
    let err = store.ask_get(bad).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    db.drop_schema().await;
}

/// The `wa_reply` rows to the bullion group: `(reply_to is NULL, text)`, oldest first.
async fn bullion_questions(db: &TestDb) -> Vec<(bool, String)> {
    sqlx::query(
        "SELECT payload->>'reply_to' IS NULL AS no_reply_to, payload->>'text' AS text \
         FROM outbox WHERE kind = 'wa_reply' AND payload->>'chat_jid' = 'bullion@g.us' ORDER BY id",
    )
    .fetch_all(&db.pool)
    .await
    .unwrap()
    .iter()
    .map(|r| (r.get("no_reply_to"), r.get("text")))
    .collect()
}

/// CR-162: `ask_insert` queues the question to the ask's group in the caller's txn.
#[tokio::test]
async fn ask_insert_queues_the_question_with_the_sqoff_mcx() {
    let Some(db) = test_db("ask_question_mcx").await else {
        return;
    };
    let b = seed_base(&db).await;
    let trade = seed_trade(&db, &b, 42, kg(35), Some(15_300_000), Some(75_200)).await;
    let store = PgSettleStore::new(db.pool.clone());
    let mut tx = db.tx().await;
    store
        .ask_insert(&mut tx, "Q-001", &cut_ask(trade, b.party))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        bullion_questions(&db).await,
        vec![(
            true,
            "Q-001 Cut on REF-42: 35 kg, sq-off MCX 152000. Reply to this message with the \
             buyback premium."
                .to_owned()
        )]
    );
    db.drop_schema().await;
}

/// CR-162: a re-ask without a sq-off MCX drops the MCX clause.
#[tokio::test]
async fn ask_insert_queues_the_question_without_a_sqoff_mcx() {
    let Some(db) = test_db("ask_question_no_mcx").await else {
        return;
    };
    let b = seed_base(&db).await;
    let trade = seed_trade(&db, &b, 42, kg(35), Some(15_300_000), Some(75_200)).await;
    let store = PgSettleStore::new(db.pool.clone());
    let mut ask = cut_ask(trade, b.party);
    ask.sqoff_mcx = None;
    ask.qty = Qty::from_e4(12_500);
    let mut tx = db.tx().await;
    store.ask_insert(&mut tx, "Q-002", &ask).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        bullion_questions(&db).await,
        vec![(
            true,
            "Q-002 Cut on REF-42: 1.25 kg. Reply to this message with the buyback premium."
                .to_owned()
        )]
    );
    db.drop_schema().await;
}

/// CR-162: the ask and its question share the caller's txn; no commit leaves neither.
#[tokio::test]
async fn ask_insert_rolled_back_leaves_no_ask_and_no_question() {
    let Some(db) = test_db("ask_question_rollback").await else {
        return;
    };
    let b = seed_base(&db).await;
    let trade = seed_trade(&db, &b, 42, kg(35), Some(15_300_000), Some(75_200)).await;
    let store = PgSettleStore::new(db.pool.clone());
    let mut tx = db.tx().await;
    store
        .ask_insert(&mut tx, "Q-001", &cut_ask(trade, b.party))
        .await
        .unwrap();
    // Inside the txn the question is written; dropping the txn without commit undoes it.
    assert_eq!(
        tx.fetch_i64(
            "SELECT count(*) FROM outbox WHERE kind = 'wa_reply' \
             AND payload->>'chat_jid' = 'bullion@g.us'",
            &[],
        )
        .await
        .unwrap(),
        Some(1)
    );
    drop(tx);
    assert_eq!(
        db.count("SELECT count(*) FROM ask WHERE kind = 'settle_prem'")
            .await,
        0
    );
    assert_eq!(db.count("SELECT count(*) FROM outbox").await, 0);
    db.drop_schema().await;
}

/// CR-162: a question that writes no row (no such trade) is INTERNAL and the txn keeps nothing.
#[tokio::test]
async fn ask_insert_for_a_missing_trade_is_internal_and_writes_nothing() {
    let Some(db) = test_db("ask_question_no_trade").await else {
        return;
    };
    let b = seed_base(&db).await;
    let trade = seed_trade(&db, &b, 42, kg(35), Some(15_300_000), Some(75_200)).await;
    let store = PgSettleStore::new(db.pool.clone());
    let missing = cut_ask(TradeId::new(trade.get() + 999), b.party);
    let mut tx = db.tx().await;
    let err = store
        .ask_insert(&mut tx, "Q-001", &missing)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    drop(tx);
    assert_eq!(
        db.count("SELECT count(*) FROM ask WHERE kind = 'settle_prem'")
            .await,
        0
    );
    assert_eq!(db.count("SELECT count(*) FROM outbox").await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn trade_get_and_trade_lock_read_the_trade() {
    let Some(db) = test_db("trade_read").await else {
        return;
    };
    let b = seed_base(&db).await;
    let trade = seed_trade(&db, &b, 42, kg(35), Some(15_300_000), Some(75_200)).await;
    let store = PgSettleStore::new(db.pool.clone());
    let want = TradeRow {
        version: Version::new(3),
        qty: kg(35),
        party: b.party,
        booking_serial: 42,
        sell_net: rs(153_752),
    };
    assert_eq!(store.trade_get(trade).await.unwrap(), Some(want.clone()));
    assert_eq!(
        store
            .trade_get(TradeId::new(trade.get() + 99))
            .await
            .unwrap(),
        None
    );
    let mut tx = db.tx().await;
    assert_eq!(store.trade_lock(&mut tx, trade).await.unwrap(), Some(want));
    let mut other = PgConnection::connect_with(
        &db.base
            .clone()
            .options([("search_path", db.schema.as_str())]),
    )
    .await
    .unwrap();
    assert!(
        sqlx::query("SELECT id FROM trade WHERE id = $1 FOR UPDATE NOWAIT")
            .bind(trade.get())
            .fetch_optional(&mut other)
            .await
            .is_err(),
        "trade_lock holds the trade row"
    );
    assert_eq!(
        store
            .trade_lock(&mut tx, TradeId::new(trade.get() + 99))
            .await
            .unwrap(),
        None
    );
    tx.commit().await.unwrap();
    other.close().await.unwrap();
    db.drop_schema().await;
}

#[tokio::test]
async fn an_unpriced_trade_is_validation_not_zero() {
    let Some(db) = test_db("trade_unpriced").await else {
        return;
    };
    let b = seed_base(&db).await;
    let no_mcx = seed_trade(&db, &b, 1, kg(35), None, Some(75_200)).await;
    let no_prem = seed_trade(&db, &b, 2, kg(35), Some(15_300_000), None).await;
    let store = PgSettleStore::new(db.pool.clone());
    for trade in [no_mcx, no_prem] {
        let err = store.trade_get(trade).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
        let mut tx = db.tx().await;
        let err = store.trade_lock(&mut tx, trade).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation);
        // NULL never reached column 0, so the txn is still usable.
        tx.commit().await.unwrap();
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn claim_lock_reads_attempt_and_state() {
    let Some(db) = test_db("claim_lock").await else {
        return;
    };
    seed_claim(&db, "k-progress", "IN_PROGRESS", 2).await;
    seed_claim(&db, "k-done", "DONE", 1).await;
    seed_claim(&db, "k-failed", "FAILED", 3).await;
    seed_claim(&db, "k-asked", "ASKED", 1).await;
    let store = PgSettleStore::new(db.pool.clone());
    let mut tx = db.tx().await;
    for (key, attempt_id, state) in [
        ("k-progress", 2, ClaimState::InProgress),
        ("k-done", 1, ClaimState::Done),
        ("k-failed", 3, ClaimState::Failed),
    ] {
        assert_eq!(
            store.claim_lock(&mut tx, key).await.unwrap(),
            Some(ClaimRow { attempt_id, state })
        );
    }
    assert_eq!(store.claim_lock(&mut tx, "k-none").await.unwrap(), None);
    tx.commit().await.unwrap();
    let mut tx = db.tx().await;
    let err = store.claim_lock(&mut tx, "k-asked").await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    drop(tx);
    db.drop_schema().await;
}

#[tokio::test]
async fn claim_done_stores_the_settlement_and_counts_rows() {
    let Some(db) = test_db("claim_done").await else {
        return;
    };
    seed_claim(&db, "k1", "IN_PROGRESS", 2).await;
    let store = PgSettleStore::new(db.pool.clone());
    let mut tx = db.tx().await;
    let s = SettlementId::new(77);
    assert_eq!(store.claim_done(&mut tx, "k1", 1, s).await.unwrap(), 0);
    assert_eq!(store.claim_done(&mut tx, "k1", 2, s).await.unwrap(), 1);
    assert_eq!(store.claim_done(&mut tx, "k1", 2, s).await.unwrap(), 0);
    tx.commit().await.unwrap();
    assert_eq!(
        db.count(
            "SELECT count(*) FROM msg_claim WHERE key = 'k1' AND state = 'DONE' \
             AND result = '{\"settlement_id\": 77}'::jsonb"
        )
        .await,
        1
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn ask_state_answer_and_expire() {
    let Some(db) = test_db("ask_state").await else {
        return;
    };
    let a = seed_ask(&db, "Q-001", "settle_prem").await;
    let c = seed_ask(&db, "Q-002", "settle_prem").await;
    let store = PgSettleStore::new(db.pool.clone());
    let mut tx = db.tx().await;
    assert_eq!(
        store.ask_state(&mut tx, a).await.unwrap(),
        Some(AskState::Open)
    );
    assert_eq!(store.ask_answer(&mut tx, a).await.unwrap(), 1);
    assert_eq!(store.ask_answer(&mut tx, a).await.unwrap(), 0);
    assert_eq!(
        store.ask_state(&mut tx, a).await.unwrap(),
        Some(AskState::Answered)
    );
    assert_eq!(store.ask_expire(&mut tx, a).await.unwrap(), 0);
    assert_eq!(store.ask_expire(&mut tx, c).await.unwrap(), 1);
    assert_eq!(store.ask_expire(&mut tx, c).await.unwrap(), 0);
    assert_eq!(
        store.ask_state(&mut tx, c).await.unwrap(),
        Some(AskState::Expired)
    );
    assert_eq!(
        store
            .ask_state(&mut tx, AskId::new(c.get() + 99))
            .await
            .unwrap(),
        None
    );
    tx.commit().await.unwrap();
    db.drop_schema().await;
}

#[tokio::test]
async fn settlement_insert_get_list_round_trip() {
    let Some(db) = test_db("settlement_round_trip").await else {
        return;
    };
    let b = seed_base(&db).await;
    let trade = seed_trade(&db, &b, 42, kg(35), Some(15_300_000), Some(75_200)).await;
    let a1 = seed_ask(&db, "Q-001", "settle_prem").await;
    let a2 = seed_ask(&db, "Q-002", "settle_prem").await;
    let store = PgSettleStore::new(db.pool.clone());
    let key: Vec<u8> = (0_u8..36).map(|i| i.wrapping_mul(37) ^ 0xA5).collect();
    let mut s1 = settlement(trade, a1, &key, None);
    let mut s2 = settlement(trade, a2, &[0, 255, 1, 254], Some("cut-msg-2".to_owned()));
    s2.dup_ord = 1;
    s1.id = insert_settlement(&db, &s1).await;
    s2.id = insert_settlement(&db, &s2).await;
    assert_eq!(store.settlement_get(s1.id).await.unwrap(), Some(s1.clone()));
    assert_eq!(
        db.text(
            "SELECT encode(settle_dup_key, 'hex') FROM settlement WHERE id = $1",
            s1.id.get()
        )
        .await,
        Some(hex(&key))
    );
    assert_eq!(
        store
            .settlement_get(SettlementId::new(s2.id.get() + 99))
            .await
            .unwrap(),
        None
    );
    assert_eq!(store.settlement_list().await.unwrap(), vec![s1, s2]);
    db.drop_schema().await;
}

#[tokio::test]
async fn a_duplicate_settle_dup_key_is_2009() {
    let Some(db) = test_db("settlement_dup").await else {
        return;
    };
    let b = seed_base(&db).await;
    let trade = seed_trade(&db, &b, 42, kg(35), Some(15_300_000), Some(75_200)).await;
    let a1 = seed_ask(&db, "Q-001", "settle_prem").await;
    let a2 = seed_ask(&db, "Q-002", "settle_prem").await;
    let store = PgSettleStore::new(db.pool.clone());
    insert_settlement(&db, &settlement(trade, a1, b"same-key", None)).await;
    let mut tx = db.tx().await;
    let err = store
        .settlement_insert(&mut tx, &settlement(trade, a2, b"same-key", None))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::SettleDupHeld);
    // DO NOTHING left the txn usable.
    tx.commit().await.unwrap();
    assert_eq!(db.count("SELECT count(*) FROM settlement").await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn head_lock_on_genesis_is_seq_0_and_zero_hash() {
    let Some(db) = test_db("head_lock").await else {
        return;
    };
    let store = PgSettleStore::new(db.pool.clone());
    let mut tx = db.tx().await;
    let head = store.head_lock(&mut tx).await.unwrap();
    assert_eq!(
        head,
        Head {
            seq: EventSeq::new(0),
            hash: [0; 32]
        }
    );
    tx.commit().await.unwrap();
    db.drop_schema().await;
}

#[tokio::test]
async fn head_write_inserts_events_moves_head_and_queues_the_post() {
    let Some(db) = test_db("head_write").await else {
        return;
    };
    let store = PgSettleStore::new(db.pool.clone());
    let h1: Hash32 = std::array::from_fn(|i| u8::try_from(i).unwrap().wrapping_mul(7) | 0x80);
    let h2: Hash32 = std::array::from_fn(|i| 0xFF - u8::try_from(i).unwrap());
    let mut e1 = event("settlement.settled", NOV_10 + 1);
    e1.after = Some("{\"trade_id\":1,\"note\":\"it's\"}".to_owned());
    e1.msg_id = Some("answer-1".to_owned());
    e1.parse = Some(ParseStamp::new(ParseMethod::Ai, 12));
    e1.asset_sha256 = Some([0xAB; 32]);
    let mut e2 = event("note.issued", NOV_10 + 2);
    e2.before = Some("{}".to_owned());
    e2.unit_snapshot = Some("{\"kg\":1}".to_owned());
    let events = vec![
        ChainedEvent {
            seq: EventSeq::new(1),
            prev_hash: [0; 32],
            event: e1,
            hash: h1,
        },
        ChainedEvent {
            seq: EventSeq::new(2),
            prev_hash: h1,
            event: e2,
            hash: h2,
        },
    ];
    let post = DeliveryPost {
        chat_jid: "delivery@g.us".to_owned(),
        mentions: vec!["919800000001@s.whatsapp.net".to_owned()],
        settlement: SettlementId::new(7),
        note: None,
    };
    let mut tx = db.tx().await;
    let err = store.head_write(&mut tx, &[], &post).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    store.head_lock(&mut tx).await.unwrap();
    store.head_write(&mut tx, &events, &post).await.unwrap();
    tx.commit().await.unwrap();

    assert_eq!(db.count("SELECT count(*) FROM event").await, 2);
    assert_eq!(
        db.text("SELECT encode(hash, 'hex') FROM event WHERE seq = $1", 1)
            .await,
        Some(hex(&h1))
    );
    assert_eq!(
        db.text(
            "SELECT encode(prev_hash, 'hex') FROM event WHERE seq = $1",
            2
        )
        .await,
        Some(hex(&h1))
    );
    assert_eq!(
        db.text(
            "SELECT encode(asset_sha256, 'hex') FROM event WHERE seq = $1",
            1
        )
        .await,
        Some(hex(&[0xAB; 32]))
    );
    assert_eq!(
        db.count(
            "SELECT count(*) FROM event WHERE seq = 1 AND after->>'note' = 'it''s' \
             AND parse->>'method' = 'ai' AND (parse->>'latency_ms')::int = 12 \
             AND msg_id = 'answer-1' AND source = 'wa' AND before IS NULL \
             AND at = timestamptz 'epoch' + interval '1794290400000001 microseconds'"
        )
        .await,
        1
    );
    assert_eq!(
        db.count(
            "SELECT count(*) FROM event WHERE seq = 2 AND before = '{}'::jsonb \
             AND unit_snapshot = '{\"kg\":1}'::jsonb AND parse IS NULL AND asset_sha256 IS NULL \
             AND msg_id IS NULL"
        )
        .await,
        1
    );
    assert_eq!(
        db.count(
            "SELECT count(*) FROM outbox WHERE kind = 'wa_reply' AND state = 'NEW' AND payload = \
             '{\"chat_jid\": \"delivery@g.us\", \"mentions\": [\"919800000001@s.whatsapp.net\"], \
             \"settlement_id\": 7, \"note_id\": null}'::jsonb"
        )
        .await,
        1
    );
    let mut tx = db.tx().await;
    assert_eq!(
        store.head_lock(&mut tx).await.unwrap(),
        Head {
            seq: EventSeq::new(2),
            hash: h2
        }
    );
    tx.commit().await.unwrap();
    db.drop_schema().await;
}

#[tokio::test]
async fn stored_returns_the_settlement_and_its_issued_note() {
    let Some(db) = test_db("stored").await else {
        return;
    };
    let b = seed_base(&db).await;
    let trade = seed_trade(&db, &b, 42, kg(35), Some(15_300_000), Some(75_200)).await;
    let a1 = seed_ask(&db, "Q-001", "settle_prem").await;
    let a2 = seed_ask(&db, "Q-002", "settle_prem").await;
    let a3 = seed_ask(&db, "Q-003", "settle_prem").await;
    let store = PgSettleStore::new(db.pool.clone());
    let s = series(&db, &b, NoteKind::Dn).await;
    let mut s1 = settlement(trade, a1, b"k1", Some("cut-1".to_owned()));
    s1.id = insert_settlement(&db, &s1).await;
    let mut old = record(&b, Some(s1.id), None);
    old.note.id = insert_note(&db, &old, s.id, 1).await;
    let mut tx = db.tx().await;
    PgNoteStore::new(db.pool.clone())
        .note_supersede(&mut tx, old.note.id)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let mut live = record(&b, Some(s1.id), Some("live".to_owned()));
    live.note.supersedes = Some(old.note.id);
    live.note.id = insert_note(&db, &live, s.id, 2).await;
    // A zero-amount settlement has no note.
    let mut s2 = settlement(trade, a2, b"k2", None);
    s2.id = insert_settlement(&db, &s2).await;

    let mut tx = db.tx().await;
    assert_eq!(
        store.stored(&mut tx, a1).await.unwrap(),
        Some((s1, Some(live.note)))
    );
    assert_eq!(store.stored(&mut tx, a2).await.unwrap(), Some((s2, None)));
    assert_eq!(store.stored(&mut tx, a3).await.unwrap(), None);
    tx.commit().await.unwrap();
    db.drop_schema().await;
}

#[tokio::test]
async fn ask_series_lock_creates_then_reuses_the_q_row() {
    let Some(db) = test_db("ask_series_lock").await else {
        return;
    };
    let store = PgSettleStore::new(db.pool.clone());
    let notes = PgNoteStore::new(db.pool.clone());
    // No issuer row: the Q row cannot be made.
    let mut tx = db.tx().await;
    let err = store.ask_series_lock(&mut tx).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Internal);
    drop(tx);

    let b = seed_base(&db).await;
    seed_issuer(&db).await;
    let mut tx = db.tx().await;
    let q = store.ask_series_lock(&mut tx).await.unwrap();
    assert_eq!(q.next_no, 1);
    notes
        .series_advance(&mut tx, q.id, q.next_no)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let mut tx = db.tx().await;
    let again = store.ask_series_lock(&mut tx).await.unwrap();
    assert_eq!(
        again,
        SeriesRow {
            id: q.id,
            next_no: 2
        }
    );
    tx.commit().await.unwrap();
    assert_eq!(
        db.count("SELECT count(*) FROM series WHERE kind = 'Q'")
            .await,
        1
    );
    assert_eq!(
        db.count("SELECT issuer_id FROM series WHERE kind = 'Q' AND fy = '-'")
            .await,
        b.issuer.get()
    );
    db.drop_schema().await;
}

#[tokio::test]
async fn injection_text_round_trips_verbatim() {
    let Some(db) = test_db("injection").await else {
        return;
    };
    let b = seed_base(&db).await;
    let trade = seed_trade(&db, &b, 42, kg(35), Some(15_300_000), Some(75_200)).await;
    let notes = PgNoteStore::new(db.pool.clone());
    let store = PgSettleStore::new(db.pool.clone());

    let mut rec = record(&b, None, Some(NASTY.to_owned()));
    let mut tx = db.tx().await;
    rec.note.id = notes.note_insert(&mut tx, &rec).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(notes.note_get(rec.note.id).await.unwrap(), Some(rec));

    let mut ask = cut_ask(trade, b.party);
    ask.cut_sender = NASTY.to_owned();
    ask.cut_msg_id = Some(NASTY.to_owned());
    let mut tx = db.tx().await;
    let id = store.ask_insert(&mut tx, NASTY, &ask).await.unwrap();
    tx.commit().await.unwrap();
    assert_eq!(store.ask_get(id).await.unwrap(), Some(ask));
    let questions = bullion_questions(&db).await;
    assert_eq!(questions.len(), 1);
    assert!(
        questions[0]
            .1
            .starts_with(&format!("{NASTY} Cut on REF-42: "))
    );

    let mut s = settlement(trade, id, NASTY.as_bytes(), Some(NASTY.to_owned()));
    s.id = insert_settlement(&db, &s).await;
    assert_eq!(store.settlement_get(s.id).await.unwrap(), Some(s));

    for table in [
        "note",
        "note_number",
        "settlement",
        "ask",
        "trade",
        "series",
        "event",
        "outbox",
    ] {
        let exists: bool = sqlx::query_scalar("SELECT to_regclass($1) IS NOT NULL")
            .bind(table)
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert!(exists, "{table} still exists");
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn settle_confirm_in_on_pg_stores() {
    let Some(db) = test_db("settle_confirm").await else {
        return;
    };
    let b = seed_base(&db).await;
    // Sell net 153752 rupees/kg: MCX 153000 + premium 752.
    let trade = seed_trade(&db, &b, 42, kg(35), Some(15_300_000), Some(75_200)).await;
    let store = PgSettleStore::new(db.pool.clone());
    let notes = PgNoteStore::new(db.pool.clone());
    let mut tx = db.tx().await;
    let q = store.ask_series_lock(&mut tx).await.unwrap();
    let ask = store
        .ask_insert(&mut tx, "Q-001", &cut_ask(trade, b.party))
        .await
        .unwrap();
    notes
        .series_advance(&mut tx, q.id, q.next_no)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    seed_claim(&db, "answer-msg-1", "IN_PROGRESS", 1).await;

    let mut values = HashMap::new();
    values.insert("default_issuer".to_owned(), b.issuer.get().to_string());
    let ports = SettlePorts {
        db: Arc::new(PgTestDb {
            pool: db.pool.clone(),
        }),
        settings: Arc::new(TestSettings { values }),
        clock: Arc::new(TestClock {
            now: UtcTime::from_unix_micros(NOV_10),
        }),
    };
    let config = SettleConfig {
        bullion_jid: "bullion@g.us".to_owned(),
        delivery_jid: "delivery@g.us".to_owned(),
    };
    let hash: fn(&Hash32, EventSeq, &NewEvent) -> Result<Hash32, Error> = test_hash;
    let svc = Settle::new(
        ports,
        notes.clone(),
        store.clone(),
        LeftCutter(Qty::from_e4(0)),
        hash,
        config,
    );
    let mut ctx = WriteCtx::new(Source::Wa, "919800000002@s.whatsapp.net");
    ctx.msg_id = Some("answer-msg-1".to_owned());
    let (s, n) = match svc.confirm_in(&ctx, ask, "73900".to_owned()).await.unwrap() {
        Confirmed::Settled(s, n) => (s, n),
        other => panic!("expected Settled, got {other:?}"),
    };
    let n = n.expect("a DN for 35,455");
    assert_eq!(s.amount_rupee, 35_455);
    assert_eq!(n.amount_rupee, 35_455);
    assert_eq!(n.kind, NoteKind::Dn);
    assert_eq!(store.settlement_get(s.id).await.unwrap(), Some(s.clone()));
    assert_eq!(notes.note_get(n.id).await.unwrap().unwrap().note, n);

    assert_eq!(db.count("SELECT count(*) FROM settlement").await, 1);
    assert_eq!(
        db.count("SELECT count(*) FROM note WHERE status = 'ISSUED'")
            .await,
        1
    );
    assert_eq!(
        db.count("SELECT count(*) FROM note_number WHERE state = 'ISSUED'")
            .await,
        1
    );
    assert_eq!(
        db.count("SELECT count(*) FROM ask WHERE state = 'ANSWERED'")
            .await,
        1
    );
    assert_eq!(
        db.count(
            "SELECT count(*) FROM msg_claim WHERE state = 'DONE' AND (result->>'settlement_id') \
             IS NOT NULL"
        )
        .await,
        1
    );
    assert_eq!(db.count("SELECT count(*) FROM event").await, 2);
    assert_eq!(
        db.count("SELECT last_seq FROM ledger_head WHERE id = 1")
            .await,
        2
    );
    assert_eq!(
        db.count(
            "SELECT count(*) FROM outbox WHERE kind = 'wa_reply' \
             AND payload->>'chat_jid' = 'delivery@g.us'"
        )
        .await,
        1
    );
    // A second confirm of the same ask returns the stored result and writes nothing.
    match svc.confirm_in(&ctx, ask, "73900".to_owned()).await.unwrap() {
        Confirmed::Stored(s2, n2) => {
            assert_eq!(s2, s);
            assert_eq!(n2, Some(n));
        }
        other => panic!("expected Stored, got {other:?}"),
    }
    assert_eq!(db.count("SELECT count(*) FROM event").await, 2);
    db.drop_schema().await;
}

/// CR-122: the chain a settle writes is the M02 rule. The hash closure records each
/// `(prev, seq, event)` and delegates to `ledger_event_hash`; every stored `event.hash` must equal
/// `event_hash_v1(prev, seq, None, event)` for the recorded event, each `prev_hash` must be the
/// row before's hash (genesis for the first), and `ledger_head` must hold the last seq and hash.
#[tokio::test]
async fn settle_chain_matches_ledger_event_hash_v1() {
    let Some(db) = test_db("settle_hash").await else {
        return;
    };
    let b = seed_base(&db).await;
    let trade = seed_trade(&db, &b, 42, kg(35), Some(15_300_000), Some(75_200)).await;
    let store = PgSettleStore::new(db.pool.clone());
    let notes = PgNoteStore::new(db.pool.clone());
    let mut tx = db.tx().await;
    let q = store.ask_series_lock(&mut tx).await.unwrap();
    let ask = store
        .ask_insert(&mut tx, "Q-001", &cut_ask(trade, b.party))
        .await
        .unwrap();
    notes
        .series_advance(&mut tx, q.id, q.next_no)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    seed_claim(&db, "answer-hash-1", "IN_PROGRESS", 1).await;

    let mut values = HashMap::new();
    values.insert("default_issuer".to_owned(), b.issuer.get().to_string());
    let ports = SettlePorts {
        db: Arc::new(PgTestDb {
            pool: db.pool.clone(),
        }),
        settings: Arc::new(TestSettings { values }),
        clock: Arc::new(TestClock {
            now: UtcTime::from_unix_micros(NOV_10),
        }),
    };
    let config = SettleConfig {
        bullion_jid: "bullion@g.us".to_owned(),
        delivery_jid: "delivery@g.us".to_owned(),
    };
    let seen: Arc<Mutex<Vec<(Hash32, EventSeq, NewEvent)>>> = Arc::default();
    let rec = seen.clone();
    let hash = move |prev: &Hash32, seq: EventSeq, event: &NewEvent| {
        rec.lock().unwrap().push((*prev, seq, event.clone()));
        ledger_event_hash(prev, seq, event)
    };
    let svc = Settle::new(
        ports,
        notes,
        store,
        LeftCutter(Qty::from_e4(0)),
        hash,
        config,
    );
    let mut ctx = WriteCtx::new(Source::Wa, "919800000002@s.whatsapp.net");
    ctx.msg_id = Some("answer-hash-1".to_owned());
    match svc.confirm_in(&ctx, ask, "73900".to_owned()).await.unwrap() {
        Confirmed::Settled(_, Some(_)) => {}
        other => panic!("expected Settled with a note, got {other:?}"),
    }

    let seen = seen.lock().unwrap().clone();
    let rows: Vec<(i64, Vec<u8>, Vec<u8>)> =
        sqlx::query_as("SELECT seq, prev_hash, hash FROM event ORDER BY seq")
            .fetch_all(&db.pool)
            .await
            .unwrap();
    assert_eq!(rows.len(), 2, "settled + issued events");
    assert_eq!(seen.len(), rows.len(), "one hash call per stored event");
    let mut prev: Hash32 = [0; 32];
    for ((seq, prev_hash, hash), (r_prev, r_seq, r_event)) in rows.iter().zip(&seen) {
        let want = event_hash_v1(r_prev, *r_seq, None, r_event, &Bump::new()).unwrap();
        assert_eq!(*seq, r_seq.get());
        assert_eq!(hash.as_slice(), want.as_slice(), "event {seq} hash");
        assert_eq!(prev_hash.as_slice(), r_prev.as_slice(), "event {seq} prev");
        assert_eq!(prev_hash.as_slice(), prev.as_slice(), "event {seq} chains");
        prev = want;
    }
    let (last_seq, last_hash): (i64, Vec<u8>) =
        sqlx::query_as("SELECT last_seq, last_hash FROM ledger_head WHERE id = 1")
            .fetch_one(&db.pool)
            .await
            .unwrap();
    assert_eq!(last_seq, rows.last().unwrap().0);
    assert_eq!(last_hash.as_slice(), prev.as_slice());
    db.drop_schema().await;
}

// ---------------------------------------------------------------- TradeCutter

/// A 35 kg trade at version 3 with no allocations; `fail` makes the lock step `BUSY`.
struct TestCutStore {
    fail: bool,
}

impl CutStore for TestCutStore {
    async fn lock_allocations(
        &self,
        _tx: &mut Box<dyn Tx>,
        _trade: TradeId,
    ) -> Result<CutSnapshot, Error> {
        if self.fail {
            return Err(Error::new(ErrorCode::Busy, "test store busy"));
        }
        Ok(CutSnapshot {
            qty: kg(35),
            version: Version::new(3),
            delivered_qty: Qty::from_e4(0),
            delivered_peti: 0,
            rows: Vec::new(),
        })
    }

    async fn reverse_allocations(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ids: &[AllocationId],
    ) -> Result<u64, Error> {
        Ok(0)
    }

    async fn set_trade_qty(
        &self,
        _tx: &mut Box<dyn Tx>,
        _trade: TradeId,
        expected: Version,
        _qty: Qty,
    ) -> Result<Version, Error> {
        Ok(Version::new(expected.get() + 1))
    }
}

/// A `Tx` that runs nothing (the test store takes no SQL).
struct NoTx;

#[async_trait]
impl Tx for NoTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        Ok(())
    }
}

#[tokio::test]
async fn trade_cutter_returns_the_qty_left() {
    let cutter = TradeCutter::new(TestCutStore { fail: false });
    let mut tx: Box<dyn Tx> = Box::new(NoTx);
    let left = cutter.cut(&mut tx, TradeId::new(1), kg(10)).await.unwrap();
    assert_eq!(left, kg(25));
}

#[tokio::test]
async fn trade_cutter_passes_store_and_cut_errors_through() {
    let cutter = TradeCutter::new(TestCutStore { fail: true });
    let mut tx: Box<dyn Tx> = Box::new(NoTx);
    let err = cutter
        .cut(&mut tx, TradeId::new(1), kg(10))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Busy);
    assert_eq!(err.detail, "test store busy");

    let cutter = TradeCutter::new(TestCutStore { fail: false });
    let err = cutter
        .cut(&mut tx, TradeId::new(1), kg(36))
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
}

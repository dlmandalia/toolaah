//! The handoff and queue stack the benches run: the test `Tx` and `Db` over a `toolaah_app` pool
//! (as `tests/pg/main.rs`), the test-side `HandoffStore` that reads rows as the FR-118 DO pack and
//! delegates every lock and write to `PgHandoffStore`, a `Ledger` that must not be called, and the
//! seed rows.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use sqlx::postgres::PgArguments;
use sqlx::query::Query;
use sqlx::{PgConnection, PgPool, Postgres, Row, Transaction};
use tokio::sync::{mpsc, watch};
use toolaah_clock::{FakeClock, UtcTime};
use toolaah_outbox::handoff::{
    Allowlist, DestClass, Destination, GateRead, Handoff, HandoffRow, HandoffState, HandoffStore,
};
use toolaah_outbox::pg::PgHandoffStore;
use toolaah_outbox::queue::Jitter;
use toolaah_ports::{Db, Error, ErrorCode, Ledger, NewEvent, Param, Tx};
use toolaah_types::{EventSeq, OutboxId, PartyId};

/// The DM every timed row goes to: a `wa_jid` destination, so the handoff takes the gated path.
pub const DM: &str = "919800000001@s.whatsapp.net";

/// The row read of the test-side `read_row`: kind, `payload->>'to'`, `payload->>'claim_key'` and
/// state as one JSON array (one bound-parameter read, no lock).
const READ_ROW: &str = "SELECT json_build_array(kind, payload->>'to', payload->>'claim_key', state)::text \
     FROM outbox WHERE id = $1";

/// The current allowlist value and its `ver` (the version `PgHandoffStore::allowlist_version`
/// reads).
const LOAD_ALLOWLIST: &str = "SELECT json_build_array(ver, value)::text FROM setting \
     WHERE key = 'lks_jid_allowlist' ORDER BY ver DESC LIMIT 1";

/// sqlx error to port error, as `toolaah-db/src/db/error.rs` maps it; the detail keeps the
/// SQLSTATE so the contention counts can tell `40P01` from `40001`.
fn map(e: sqlx::Error) -> Error {
    let state = match &e {
        sqlx::Error::Database(db) => db.code().map(|c| c.into_owned()),
        _ => None,
    };
    let code = match state.as_deref() {
        Some("55P03") => ErrorCode::Busy,
        Some("40P01" | "40001") => ErrorCode::RetryExhausted,
        _ if matches!(e, sqlx::Error::PoolTimedOut) => ErrorCode::Busy,
        _ => ErrorCode::Internal,
    };
    Error::new(
        code,
        format!("db sqlstate={}: {e}", state.as_deref().unwrap_or("-")),
    )
}

/// The SQLSTATE `map` kept in `err`, if any.
pub fn sqlstate(err: &Error) -> Option<&str> {
    let rest = err.detail.strip_prefix("db sqlstate=")?;
    let state = rest.split(':').next()?;
    (state != "-").then_some(state)
}

fn bind<'q>(
    mut q: Query<'q, Postgres, PgArguments>,
    params: &[Param],
) -> Query<'q, Postgres, PgArguments> {
    for p in params {
        q = match *p {
            Param::I64(v) => q.bind(v),
            Param::Text(ref v) => q.bind(v.to_string()),
            Param::Bool(v) => q.bind(v),
        };
    }
    q
}

/// Test-only `Tx`: BEGIN, `lock_timeout` 1 s, `execute` / `fetch_i64` / `fetch_text` / `commit`;
/// dropping it rolls back.
pub struct TestTx {
    tx: Transaction<'static, Postgres>,
}

impl TestTx {
    pub async fn begin(pool: &PgPool) -> Result<Box<dyn Tx>, Error> {
        let mut tx = pool.begin().await.map_err(map)?;
        sqlx::query("SET LOCAL lock_timeout = '1s'")
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        Ok(Box::new(TestTx { tx }))
    }
}

#[async_trait]
impl Tx for TestTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.tx.commit().await.map_err(map)
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        let done = bind(sqlx::query(sql), params)
            .execute(&mut *self.tx)
            .await
            .map_err(map)?;
        Ok(done.rows_affected())
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        let row = bind(sqlx::query(sql), params)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(map)?;
        row.map(|r| r.try_get::<i64, _>(0)).transpose().map_err(map)
    }

    async fn fetch_text(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<String>, Error> {
        let row = bind(sqlx::query(sql), params)
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(map)?;
        row.map(|r| r.try_get::<Option<String>, _>(0))
            .transpose()
            .map(Option::flatten)
            .map_err(map)
    }
}

/// Test `Db` handing out `TestTx`s from a `toolaah_app` pool.
pub struct TestDbPort {
    pub pool: PgPool,
}

#[async_trait]
impl Db for TestDbPort {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        TestTx::begin(&self.pool).await
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// Holds handoffs right after their gate FOR SHARE read until released (`gate_close_20`).
pub struct Pause {
    arrived: mpsc::UnboundedSender<()>,
    release: watch::Receiver<bool>,
}

/// The armed side of a `Pause`: counts arrivals and releases them.
pub struct PauseCtl {
    pub arrived: mpsc::UnboundedReceiver<()>,
    pub release: watch::Sender<bool>,
}

/// A `Pause` and its control.
pub fn pause() -> (Pause, PauseCtl) {
    let (atx, arx) = mpsc::unbounded_channel();
    let (rtx, rrx) = watch::channel(false);
    (
        Pause {
            arrived: atx,
            release: rrx,
        },
        PauseCtl {
            arrived: arx,
            release: rtx,
        },
    )
}

/// `HandoffStore` for the benches: `read_row` and `load_allowlist` are plain bound-parameter reads
/// (`PgHandoffStore` returns `INTERNAL` for both, evidence/U2.00j/defects.md (b)); every row is the
/// FR-118 DO pack (global gate only, no `party_send_switch` lock: CR-072 D2). Every other method is
/// `PgHandoffStore`'s.
#[derive(Default)]
pub struct BenchStore {
    inner: PgHandoffStore,
    pause: Mutex<Option<Arc<Pause>>>,
}

impl BenchStore {
    /// From now on, each `read_gate` that returns waits for `p` to be released.
    pub fn arm(&self, p: Pause) {
        *self.pause.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(p));
    }

    pub fn disarm(&self) {
        *self.pause.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

fn state(s: &str) -> Result<HandoffState, Error> {
    Ok(match s {
        "NEW" => HandoffState::New,
        "CLAIMED" => HandoffState::Claimed,
        "DONE" => HandoffState::Done,
        "DEAD" => HandoffState::Dead,
        "HELD_GATED" => HandoffState::HeldGated,
        "HELD_EXPIRED" => HandoffState::HeldExpired,
        _ => return Err(internal("unknown outbox state")),
    })
}

#[async_trait]
impl HandoffStore for BenchStore {
    async fn read_row(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
    ) -> Result<Option<HandoffRow>, Error> {
        let Some(text) = tx.fetch_text(READ_ROW, &[Param::I64(id.get())]).await? else {
            return Ok(None);
        };
        let (kind, to, key, st): (String, Option<String>, Option<String>, String) =
            serde_json::from_str(&text).map_err(|_| internal("bad outbox row"))?;
        let dest = to.map_or(Destination::None, Destination::WaJid);
        let mut row = HandoffRow::new(id, &kind, dest);
        row.claim_key = key;
        row.state = state(&st)?;
        row.do_pack = true;
        Ok(Some(row))
    }

    async fn share_claim(&self, tx: &mut Box<dyn Tx>, key: &str) -> Result<(), Error> {
        self.inner.share_claim(tx, key).await
    }

    async fn lock_new(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<bool, Error> {
        self.inner.lock_new(tx, id).await
    }

    async fn allowlist_version(&self, tx: &mut Box<dyn Tx>) -> Result<i64, Error> {
        self.inner.allowlist_version(tx).await
    }

    async fn load_allowlist(&self, tx: &mut Box<dyn Tx>) -> Result<Allowlist, Error> {
        let Some(text) = tx.fetch_text(LOAD_ALLOWLIST, &[]).await? else {
            return Ok(Allowlist::default());
        };
        let (version, jids): (i64, BTreeSet<String>) =
            serde_json::from_str(&text).map_err(|_| internal("bad lks_jid_allowlist"))?;
        Ok(Allowlist { version, jids })
    }

    async fn number_parties(&self, tx: &mut Box<dyn Tx>, jid: &str) -> Result<Vec<PartyId>, Error> {
        self.inner.number_parties(tx, jid).await
    }

    async fn read_gate(
        &self,
        tx: &mut Box<dyn Tx>,
        parties: &[PartyId],
    ) -> Result<GateRead, Error> {
        let read = self.inner.read_gate(tx, parties).await?;
        let armed = self
            .pause
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(p) = armed {
            let _ = p.arrived.send(());
            let mut release = p.release.clone();
            let _ = release.wait_for(|go| *go).await;
        }
        Ok(read)
    }

    async fn set_dest_class(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
        class: DestClass,
    ) -> Result<(), Error> {
        self.inner.set_dest_class(tx, id, class).await
    }

    async fn set_held(&self, tx: &mut Box<dyn Tx>, id: OutboxId, at: UtcTime) -> Result<(), Error> {
        self.inner.set_held(tx, id, at).await
    }

    async fn set_claimed(
        &self,
        tx: &mut Box<dyn Tx>,
        id: OutboxId,
        until: UtcTime,
        gate_version: Option<i32>,
    ) -> Result<(), Error> {
        self.inner.set_claimed(tx, id, until, gate_version).await
    }

    async fn held_rows(&self, tx: &mut Box<dyn Tx>) -> Result<Vec<(OutboxId, UtcTime)>, Error> {
        self.inner.held_rows(tx).await
    }

    async fn trading_day_end(&self, tx: &mut Box<dyn Tx>) -> Result<String, Error> {
        self.inner.trading_day_end(tx).await
    }

    async fn expire(&self, tx: &mut Box<dyn Tx>, id: OutboxId) -> Result<bool, Error> {
        self.inner.expire(tx, id).await
    }
}

/// `Ledger` of the handoff stack. The open gated path writes no event, so `append` fails the test
/// unless `holds_ok`; then it takes the `outbox.held` event of a handoff that read the gate after a
/// close (a `gate_close_20` late handoff) and writes nothing.
pub struct TestLedger {
    holds_ok: bool,
    seq: AtomicI64,
}

impl TestLedger {
    pub fn never() -> TestLedger {
        TestLedger {
            holds_ok: false,
            seq: AtomicI64::new(0),
        }
    }

    pub fn holds_ok() -> TestLedger {
        TestLedger {
            holds_ok: true,
            seq: AtomicI64::new(0),
        }
    }
}

#[async_trait]
impl Ledger for TestLedger {
    async fn append(&self, _tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
        assert!(
            self.holds_ok && event.action == "outbox.held",
            "the open gated handoff must not append an event: {event:?}"
        );
        Ok(EventSeq::new(self.seq.fetch_add(1, Ordering::Relaxed) + 1))
    }

    async fn reverse(
        &self,
        _tx: &mut Box<dyn Tx>,
        _reverses: EventSeq,
        event: NewEvent,
    ) -> Result<EventSeq, Error> {
        panic!("the handoff must not reverse an event: {event:?}")
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        panic!("the handoff must not verify the chain")
    }
}

pub struct NoJitter;

impl Jitter for NoJitter {
    fn sample(&self, _max: Duration) -> Duration {
        Duration::ZERO
    }
}

/// A fake clock at the DB `now()` (claim leases are stamped from it).
pub async fn clock(pool: &PgPool) -> Arc<FakeClock> {
    let now: i64 = sqlx::query_scalar("SELECT (extract(epoch FROM now()) * 1000000)::bigint")
        .fetch_one(pool)
        .await
        .unwrap();
    Arc::new(FakeClock::new(UtcTime::from_unix_micros(now)))
}

/// `Handoff` over `pool` with a `BenchStore` and `ledger`; returns the store too.
pub async fn handoff(pool: &PgPool, ledger: TestLedger) -> (Handoff, Arc<BenchStore>) {
    let store = Arc::new(BenchStore::default());
    let handoff = Handoff::new(
        Arc::new(TestDbPort { pool: pool.clone() }),
        Arc::clone(&store) as Arc<dyn HandoffStore>,
        Arc::new(ledger),
        clock(pool).await,
    );
    (handoff, store)
}

/// The `wa_file` payload to `DM` continuing claim `key`.
pub fn payload(key: &str) -> String {
    serde_json::json!({ "to": DM, "claim_key": key, "file": "cr194.pdf" }).to_string()
}

/// Seeds (as the owner) one `IN_PROGRESS` `msg_claim` row `<prefix><i>` and one `NEW` `wa_file`
/// row continuing it, for i in `0..n`; returns `(key, outbox id)` pairs in order.
pub async fn seed_rows(su: &mut PgConnection, prefix: &str, n: i64) -> Vec<(String, OutboxId)> {
    sqlx::query(
        "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until) \
         SELECT $1 || g, 'IN_PROGRESS', 1, 1, now() + interval '1 hour' \
         FROM generate_series(0, $2 - 1) g",
    )
    .bind(prefix)
    .bind(n)
    .execute(&mut *su)
    .await
    .unwrap();
    let rows = sqlx::query(
        "INSERT INTO outbox (kind, payload) \
         SELECT 'wa_file', jsonb_build_object('to', $3::text, 'claim_key', $1 || g, 'file', 'cr194.pdf') \
         FROM generate_series(0, $2 - 1) g ORDER BY g RETURNING id, payload->>'claim_key'",
    )
    .bind(prefix)
    .bind(n)
    .bind(DM)
    .fetch_all(&mut *su)
    .await
    .unwrap();
    let mut out: Vec<(String, OutboxId)> = rows
        .into_iter()
        .map(|r| (r.get::<String, _>(1), OutboxId::new(r.get(0))))
        .collect();
    out.sort_by_key(|(_, id)| id.get());
    out
}

/// Seeds (as the owner) one more `NEW` `wa_file` row continuing existing claim `key`.
pub async fn seed_row(su: &mut PgConnection, key: &str) -> OutboxId {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO outbox (kind, payload) VALUES ('wa_file', $1::jsonb) RETURNING id",
    )
    .bind(payload(key))
    .fetch_one(su)
    .await
    .unwrap();
    OutboxId::new(id)
}

/// Opens `outbound_gate` at `ver` (a new version row) on `toolaah_app` connection `app`.
pub async fn open_gate(app: &PgPool, ver: i32) {
    sqlx::query(
        "INSERT INTO setting (key, ver, value, set_by) \
         VALUES ('outbound_gate', $1, jsonb_build_object('state', 'OPEN', 'gate_version', $1), 'cr194')",
    )
    .bind(ver)
    .execute(app)
    .await
    .unwrap();
}

/// `(state, gate_version)` of outbox row `id`.
pub async fn row_state(pool: &PgPool, id: OutboxId) -> (String, Option<i32>) {
    let r = sqlx::query("SELECT state, gate_version FROM outbox WHERE id = $1")
        .bind(id.get())
        .fetch_one(pool)
        .await
        .unwrap();
    (r.get(0), r.get(1))
}

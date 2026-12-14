//! CR-147 (D-627; 02-prd-channels FR-72): the `outbox` worker delivers a premium `reminder` row as
//! one group `wa_reply` row for the LKS Bullion group (Settings `fr60_bullion_jid`), staged through
//! the `Outbox` slot in its own `Db` txn. A bad payload, a missing or blank jid, or no `Db` is an
//! `Err`, so the row backs off. Queue cases run on M21 `MemStore`; the live case runs on the test
//! database and prints `SKIP db` without one.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); mock closures return it.
#![allow(clippy::result_large_err)]

mod common;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use common::*;
use toolaah_clock::FakeClock;
use toolaah_core_bin::state::{AppState, Mode, StateBuilder};
use toolaah_core_bin::workers::outbox::{self, Deliver, PortDelivery};
use toolaah_outbox::queue::{Jitter, MemStore, Queue, Row, RowState};
use toolaah_ports::*;
use toolaah_types::OutboxId;

const JID: &str = "lks-bullion@g.us";

// ---------------------------------------------------------------- helpers

struct NoJitter;

impl Jitter for NoJitter {
    fn sample(&self, _max: Duration) -> Duration {
        Duration::ZERO
    }
}

/// `Db` whose txns are `MemStore::begin(MockTx)`, so rows staged in them publish on commit; counts
/// the txns it opens.
struct MemDb {
    store: Arc<MemStore>,
    opened: AtomicU32,
}

#[async_trait]
impl Db for MemDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        self.opened.fetch_add(1, Ordering::SeqCst);
        let mut inner = MockTx::new();
        inner.expect_commit().returning(|| Ok(()));
        Ok(self.store.begin(Box::new(inner)))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// Settings holding `fr60_bullion_jid` as the JSON text `jid`, or nothing (`NOT_FOUND`).
fn settings(jid: Option<&'static str>) -> MapSettings {
    MapSettings(jid.map_or_else(HashMap::new, |v| HashMap::from([("fr60_bullion_jid", v)])))
}

/// A `MemStore` queue, a `MemDb` on it, and a state whose `Outbox` slot is the queue and whose
/// `Settings` slot is `settings`.
struct Harness {
    store: Arc<MemStore>,
    queue: Arc<Queue>,
    db: Arc<MemDb>,
    state: AppState,
}

fn harness(clock: &Arc<FakeClock>, settings: MapSettings) -> Harness {
    let store = Arc::new(MemStore::new(clock.clone()));
    let queue = Arc::new(Queue::new(store.clone(), clock.clone(), Arc::new(NoJitter)));
    let db = Arc::new(MemDb {
        store: store.clone(),
        opened: AtomicU32::new(0),
    });
    let mut b = StateBuilder::new(
        clock.clone(),
        Arc::new(MockDb::new()),
        Arc::new(FakeMon::healthy()),
    );
    b.set_settings(Arc::new(settings));
    b.set_outbox(queue.clone());
    let state = b.build(Mode::Test).unwrap();
    Harness {
        store,
        queue,
        db,
        state,
    }
}

impl Harness {
    fn delivery(&self) -> PortDelivery {
        PortDelivery::with_db(self.state.ports.clone(), self.db.clone())
    }

    async fn enqueue(&self, kind: OutboxKind, payload: &str) -> OutboxId {
        let mut t = self.db.tx().await.unwrap();
        let id = self
            .queue
            .enqueue(&mut t, kind, payload.to_string())
            .await
            .unwrap();
        t.commit().await.unwrap();
        self.db.opened.store(0, Ordering::SeqCst);
        id
    }

    async fn pass(&self, d: &PortDelivery) -> usize {
        let mut batch = Vec::new();
        outbox::pass(&self.queue, d, &mut batch, &self.state.shutdown())
            .await
            .unwrap()
    }

    fn row(&self, id: OutboxId) -> Row {
        self.rows().into_iter().find(|r| r.id == id).unwrap()
    }

    fn rows(&self) -> Vec<Row> {
        self.store.snapshot().unwrap()
    }

    fn replies(&self) -> Vec<Row> {
        self.rows()
            .into_iter()
            .filter(|r| r.kind == "wa_reply")
            .collect()
    }
}

fn reminder(trade_ref: &str, waited_min: u64) -> String {
    serde_json::json!({"trade_id": 7, "trade_ref": trade_ref, "waited_min": waited_min}).to_string()
}

fn reply_json(row: &Row) -> serde_json::Value {
    serde_json::from_str(&row.payload).unwrap()
}

// ------------------------------------------------------------- (a) / (c)

/// (a) A valid reminder row: one `wa_reply` row to the bullion group naming the ref and the minutes
/// waited, the reminder row DONE. (c) A second pass adds no `wa_reply` row.
#[tokio::test]
async fn reminder_delivers_one_group_wa_reply() {
    let clock = clock();
    let h = harness(&clock, settings(Some("\" lks-bullion@g.us \"")));
    let d = h.delivery();
    let id = h
        .enqueue(
            OutboxKind::Reminder,
            r#"{"trade_id":7,"trade_ref":"S-1","waited_min":31}"#,
        )
        .await;

    assert_eq!(h.pass(&d).await, 1);
    let r = h.row(id);
    assert_eq!(r.state, RowState::Done, "reminder row completes");
    let replies = h.replies();
    assert_eq!(replies.len(), 1, "exactly one wa_reply row");
    let p = reply_json(&replies[0]);
    assert_eq!(p["chat_jid"], JID);
    assert!(p["reply_to"].is_null());
    let text = p["text"].as_str().unwrap();
    assert!(text.contains("S-1") && text.contains("31"), "{text}");
    assert_eq!(text, "Premium pending for S-1: waiting 31 min.");
    assert_eq!(h.db.opened.load(Ordering::SeqCst), 1, "one txn");

    // (c) A second pass over the same trade sends nothing more.
    clock.advance(Duration::from_secs(3600));
    h.pass(&d).await;
    assert_eq!(h.replies().len(), 1, "second pass adds no wa_reply row");
    assert_eq!(h.row(id).state, RowState::Done);
}

// ------------------------------------------------------------------- (b)

/// (b) `deliver` is `Err` with no txn opened, and through `pass` the row fails (attempts 1, not
/// DONE) and no `wa_reply` row is written. Text that is not JSON cannot be queued at all (M21
/// stages only valid JSON; 0012 `payload jsonb`), so only `deliver` sees it.
async fn rejected(jid: Option<&'static str>, payload: &str, code: ErrorCode) {
    let clock = clock();
    let h = harness(&clock, settings(jid));
    let d = h.delivery();
    let e = d.deliver("reminder", payload).await.unwrap_err();
    assert_eq!(e.code, code, "{payload}: {e}");
    assert_eq!(h.db.opened.load(Ordering::SeqCst), 0, "no txn opened");
    assert!(h.replies().is_empty(), "no wa_reply row");

    if serde_json::from_str::<serde_json::Value>(payload).is_err() {
        let mut t = h.db.tx().await.unwrap();
        let queued = h
            .queue
            .enqueue(&mut t, OutboxKind::Reminder, payload.to_string())
            .await;
        assert!(queued.is_err(), "the queue refuses text that is not JSON");
        return;
    }
    let id = h.enqueue(OutboxKind::Reminder, payload).await;
    assert_eq!(h.pass(&d).await, 1);
    let r = h.row(id);
    assert_ne!(r.state, RowState::Done);
    assert_eq!(r.attempts, 1, "attempts incremented");
    assert!(h.replies().is_empty(), "no wa_reply row");
    assert_eq!(h.db.opened.load(Ordering::SeqCst), 0, "no txn opened");
}

const BULLION: Option<&str> = Some("\"lks-bullion@g.us\"");

#[tokio::test]
async fn reminder_malformed_json_is_err() {
    rejected(
        BULLION,
        r#"{"trade_id":7,"trade_ref":"S-1""#,
        ErrorCode::Validation,
    )
    .await;
}

#[tokio::test]
async fn reminder_missing_trade_ref_is_err() {
    rejected(
        BULLION,
        r#"{"trade_id":7,"waited_min":31}"#,
        ErrorCode::Validation,
    )
    .await;
}

#[tokio::test]
async fn reminder_non_integer_waited_min_is_err() {
    rejected(
        BULLION,
        r#"{"trade_id":7,"trade_ref":"S-1","waited_min":"31"}"#,
        ErrorCode::Validation,
    )
    .await;
    rejected(
        BULLION,
        r#"{"trade_id":7,"trade_ref":"S-1","waited_min":31.5}"#,
        ErrorCode::Validation,
    )
    .await;
}

#[tokio::test]
async fn reminder_other_bad_payloads_are_err() {
    for p in [
        r#"[7,"S-1",31]"#,
        r#"{"trade_id":0,"trade_ref":"S-1","waited_min":31}"#,
        r#"{"trade_id":7,"trade_ref":"  ","waited_min":31}"#,
        r#"{"trade_id":7,"trade_ref":"S-1","waited_min":-1}"#,
    ] {
        rejected(BULLION, p, ErrorCode::Validation).await;
    }
}

#[tokio::test]
async fn reminder_bullion_jid_missing_is_err() {
    rejected(None, &reminder("S-1", 31), ErrorCode::NotFound).await;
}

#[tokio::test]
async fn reminder_bullion_jid_blank_is_err() {
    rejected(Some("\"  \""), &reminder("S-1", 31), ErrorCode::Validation).await;
    rejected(Some("42"), &reminder("S-1", 31), ErrorCode::Validation).await;
}

// ------------------------------------------------------------------- (d)

/// (d) `PortDelivery::new` has no `Db`: a valid reminder is `Err` and writes nothing.
#[tokio::test]
async fn reminder_without_db_is_err() {
    let clock = clock();
    let h = harness(&clock, settings(BULLION));
    let d = PortDelivery::new(h.state.ports.clone());
    assert!(d.deliver("reminder", &reminder("S-1", 31)).await.is_err());
    assert!(h.replies().is_empty());
}

/// An unset `Settings` or `Outbox` slot is `Err` and writes nothing.
#[tokio::test]
async fn reminder_without_settings_or_outbox_is_err() {
    let clock = clock();
    let h = harness(&clock, settings(BULLION));
    let bare = StateBuilder::new(
        clock.clone(),
        Arc::new(MockDb::new()),
        Arc::new(FakeMon::healthy()),
    )
    .build(Mode::Test)
    .unwrap();
    let d = PortDelivery::with_db(bare.ports.clone(), h.db.clone());
    assert!(d.deliver("reminder", &reminder("S-1", 31)).await.is_err());

    let mut b = StateBuilder::new(clock, Arc::new(MockDb::new()), Arc::new(FakeMon::healthy()));
    b.set_settings(Arc::new(settings(BULLION)));
    let no_outbox = b.build(Mode::Test).unwrap();
    let d = PortDelivery::with_db(no_outbox.ports.clone(), h.db.clone());
    assert!(d.deliver("reminder", &reminder("S-1", 31)).await.is_err());
    assert_eq!(h.db.opened.load(Ordering::SeqCst), 0, "no txn opened");
    assert!(h.replies().is_empty());
}

// ------------------------------------------------------------------- (e)

/// (e) A ref with `"` and `\` gives a valid JSON payload whose text round-trips the ref.
#[tokio::test]
async fn reminder_ref_is_json_escaped() {
    let clock = clock();
    let h = harness(&clock, settings(BULLION));
    let r = r#"S-"9" \x"#;
    h.delivery()
        .deliver("reminder", &reminder(r, 45))
        .await
        .unwrap();
    let replies = h.replies();
    assert_eq!(replies.len(), 1);
    let p = reply_json(&replies[0]);
    assert_eq!(p["chat_jid"], JID);
    assert_eq!(
        p["text"].as_str().unwrap(),
        format!("Premium pending for {r}: waiting 45 min.")
    );
}

/// The other kinds are unchanged: `render`, `vault_deliver` and `digest` are still `Err(Internal)`.
#[tokio::test]
async fn other_kinds_still_have_no_payload_contract() {
    let clock = clock();
    let h = harness(&clock, settings(BULLION));
    let d = h.delivery();
    for kind in ["render", "vault_deliver", "digest"] {
        let e = d.deliver(kind, "{}").await.unwrap_err();
        assert_eq!(e.code, ErrorCode::Internal);
        assert!(e.detail.contains("no payload contract"), "{kind}: {e}");
    }
    assert_eq!(h.db.opened.load(Ordering::SeqCst), 0);
}

// ----------------------------------------------------------------- live DB

/// `Db` port over a pool with no quorum pre-check: the test database has no `vps` standby, so
/// `PgDb::tx` answers `QUORUM_LOST` there (evidence/CR-145/defects.md row 6).
#[cfg(feature = "postgres")]
struct PoolDb(sqlx::PgPool);

/// `Tx` port over one sqlx txn; dropping it without `commit` rolls back.
#[cfg(feature = "postgres")]
struct PoolTx(sqlx::Transaction<'static, sqlx::Postgres>);

#[cfg(feature = "postgres")]
fn db_err(e: sqlx::Error) -> Error {
    Error::new(ErrorCode::Internal, format!("test db: {e}"))
}

#[cfg(feature = "postgres")]
fn bind<'q>(
    mut q: sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments>,
    params: &[Param],
) -> sqlx::query::Query<'q, sqlx::Postgres, sqlx::postgres::PgArguments> {
    for p in params {
        q = match p {
            Param::I64(v) => q.bind(*v),
            Param::Text(v) => q.bind(v.to_string()),
            Param::Bool(v) => q.bind(*v),
        };
    }
    q
}

#[cfg(feature = "postgres")]
#[async_trait]
impl Db for PoolDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        Ok(Box::new(PoolTx(self.0.begin().await.map_err(db_err)?)))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

#[cfg(feature = "postgres")]
#[async_trait]
impl Tx for PoolTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.0.commit().await.map_err(db_err)
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        let done = bind(sqlx::query(sql), params)
            .execute(&mut *self.0)
            .await
            .map_err(db_err)?;
        Ok(done.rows_affected())
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        use sqlx::Row;
        let row = bind(sqlx::query(sql), params)
            .fetch_optional(&mut *self.0)
            .await
            .map_err(db_err)?;
        row.map(|r| r.try_get::<i64, _>(0).map_err(db_err))
            .transpose()
    }
}

/// Live: one `reminder` row in a real `outbox` table, delivered by `pass` over the kind-scoped
/// `PgOutboxStore`: one `wa_reply` row for the ref, the reminder DONE; a second pass adds nothing.
#[cfg(feature = "postgres")]
#[tokio::test]
async fn live_reminder_delivers_one_wa_reply() {
    use sqlx::postgres::PgPoolOptions;
    use toolaah_core_bin::workers::outbox::SeqJitter;
    use toolaah_outbox::pg::PgOutboxStore;

    let Some(db) = full_db("cr147_rem").await else {
        return;
    };
    let clock = clock();
    let mut c = db.connect().await;
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO outbox (kind, payload) VALUES ('reminder', $1::jsonb) RETURNING id",
    )
    .bind(r#"{"trade_id":7,"trade_ref":"S-147","waited_min":31}"#)
    .fetch_one(&mut c)
    .await
    .unwrap();

    let pool = PgPoolOptions::new().connect_lazy_with(db.opts.clone());
    let ports = dep_ports(&db, clock.clone(), settings(BULLION));
    let mut b = StateBuilder::new(
        clock.clone(),
        Arc::new(MockDb::new()),
        Arc::new(FakeMon::healthy()),
    );
    b.set_settings(ports.settings);
    b.set_outbox(ports.outbox);
    let s = b.build(Mode::Test).unwrap();
    let store = PgOutboxStore::for_kinds(pool.clone(), &outbox::KINDS).unwrap();
    let queue = Queue::new(Arc::new(store), clock, Arc::new(SeqJitter::new(0)));
    let d = PortDelivery::with_db(s.ports.clone(), Arc::new(PoolDb(pool)));

    let replies = "SELECT count(*) FROM outbox WHERE kind = 'wa_reply' \
                   AND payload ->> 'chat_jid' = $1 AND payload -> 'reply_to' = 'null'::jsonb \
                   AND payload ->> 'text' LIKE '%S-147%31 min%'";
    let state = "SELECT state FROM outbox WHERE id = $1";
    let mut batch = Vec::new();
    let first = outbox::pass(&queue, &d, &mut batch, &s.shutdown())
        .await
        .unwrap();
    let n: i64 = sqlx::query_scalar(replies)
        .bind(JID)
        .fetch_one(&mut c)
        .await
        .unwrap();
    let st: String = sqlx::query_scalar(state)
        .bind(id)
        .fetch_one(&mut c)
        .await
        .unwrap();
    println!("live db: first pass handled {first}, wa_reply rows {n}, reminder {st}");
    assert_eq!((first, n, st.as_str()), (1, 1, "DONE"));

    let second = outbox::pass(&queue, &d, &mut batch, &s.shutdown())
        .await
        .unwrap();
    let all: i64 = sqlx::query_scalar("SELECT count(*) FROM outbox WHERE kind = 'wa_reply'")
        .fetch_one(&mut c)
        .await
        .unwrap();
    println!("live db: second pass handled {second}, wa_reply rows {all}");
    assert_eq!((second, all), (0, 1), "no second wa_reply row");

    drop(c);
    db.drop_schema().await;
}

//! U2.00q AC6 (spec requirement 7): the `reallot`, `outbox` and `holding` workers, as registered,
//! each claim only their own kinds on the CR-070 kind-scoped `PgOutboxStore`. One due `NEW` row of
//! each kind goes in; each worker then runs alone on a fresh state, and SQL shows that its row moved
//! while the other kinds' rows kept their `state`, `attempts`, `claim_until` and `due_at`, including
//! a foreign row that came due again during the run.

use std::sync::Arc;
use std::time::Duration;

use sqlx::PgConnection;
use tokio::task::JoinHandle;
use toolaah_clock::FakeClock;
use toolaah_commodity::pg::PgUnits;
use toolaah_core_bin::app;
use toolaah_core_bin::state::{AppState, Deps, Mode, Shutdown, StateBuilder};
use toolaah_core_bin::workers::{holding, outbox, reallot};
use toolaah_db::db::{DbConfig, PgDb};

use super::common::*;
use super::{dep_ports, full_db, scoped_url};

/// `(state, attempts, claim_until, due_at)` of one outbox row, times as text.
type RowState = (String, i32, Option<String>, String);

async fn row(c: &mut PgConnection, id: i64) -> RowState {
    sqlx::query_as(
        "SELECT state, attempts, claim_until::text, due_at::text FROM outbox WHERE id = $1",
    )
    .bind(id)
    .fetch_one(c)
    .await
    .unwrap()
}

async fn due(c: &mut PgConnection, kind: &str, payload: &str) -> i64 {
    sqlx::query_scalar(
        "INSERT INTO outbox (kind, payload, due_at) \
         VALUES ($1, $2::jsonb, now() - interval '1 s') RETURNING id",
    )
    .bind(kind)
    .bind(payload)
    .fetch_one(c)
    .await
    .unwrap()
}

/// Wall time passing as a DB round trip (`pg_sleep`), so workers on the DB get to run.
async fn pause(c: &mut PgConnection, secs: f64) {
    sqlx::query("SELECT pg_sleep($1)")
        .bind(secs)
        .execute(c)
        .await
        .unwrap();
}

/// A state wired by the registry on a real `PgDb` (search path on the test schema), and its clock.
async fn state(db: &TestDb) -> (AppState, Arc<FakeClock>) {
    let clock = clock();
    let pg = Arc::new(PgDb::new(DbConfig::new(scoped_url(&db.schema)), clock.clone()).unwrap());
    let ports = dep_ports(db, clock.clone(), MapSettings::issuer("1"));
    // The M06 snapshot as `app::start` loads it (CR-085).
    let units = PgUnits::new(pg.reads().clone());
    units.load().await.unwrap();
    let deps = Deps {
        db: pg.clone(),
        clock: clock.clone(),
        settings: ports.settings,
        outbox: ports.outbox,
        ledger: ports.ledger,
        pg: Some(pg.clone()),
        units: units.snapshot(),
    };
    let mut b = StateBuilder::new(clock.clone(), pg.clone(), Arc::new(FakeMon::healthy()));
    b.set_pg(pg);
    app::wire_all(&mut b, &deps);
    (b.build(Mode::Test).unwrap(), clock)
}

/// Runs one registered worker alone until `own` leaves its first state, then 1.5 s more so a
/// foreign row whose backoff ended is due again; checks every foreign row is unchanged. The
/// worker's clock moves 1 s every 50 ms of wall time, so it keeps claiming instead of sleeping on
/// `Clock`.
async fn alone(
    db: &TestDb,
    c: &mut PgConnection,
    name: &str,
    spawn: fn(&AppState, Shutdown) -> JoinHandle<()>,
    own: i64,
    foreign: &[i64],
) {
    let before_own = row(c, own).await;
    let mut before = Vec::new();
    for id in foreign {
        before.push(row(c, *id).await);
    }
    let (s, clock) = state(db).await;
    let task = spawn(&s, s.shutdown());
    tokio::time::timeout(Duration::from_secs(10), async {
        while row(c, own).await == before_own {
            pause(c, 0.05).await;
            clock.advance(Duration::from_secs(1));
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{name} worker never handled its row"));
    for _ in 0..30 {
        pause(c, 0.05).await;
        clock.advance(Duration::from_secs(1));
    }
    for (id, was) in foreign.iter().zip(before) {
        assert_eq!(row(c, *id).await, was, "{name} worker touched row {id}");
    }
    s.trigger_shutdown();
    task.await.unwrap();
    // Shutdown can drop a claim of the worker's own row whose COMMIT is already on the wire; that
    // row then stays CLAIMED until its lease ends (evidence/U2.00q/defects.md). Let such a COMMIT
    // land before the next worker's snapshot, so it is not counted against that worker.
    pause(c, 0.5).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ac6_each_worker_claims_only_its_kind() {
    let Some(db) = full_db("ac6").await else {
        return;
    };
    let mut c = db.connect().await;
    sqlx::query(
        "INSERT INTO msg_claim (key, state, attempt_id, attempts, lease_until) \
         VALUES ('ac6', 'IN_PROGRESS', 1, 1, now() + interval '60 s')",
    )
    .execute(&mut c)
    .await
    .unwrap();
    let re = due(&mut c, "reallot", r#"{"trade_id":999999,"version":1}"#).await;
    let render = due(&mut c, "render", "{}").await;
    let hold = due(&mut c, "holding", r#"{"claim_key":"ac6"}"#).await;

    alone(&db, &mut c, "reallot", reallot::spawn, re, &[render, hold]).await;
    alone(&db, &mut c, "outbox", outbox::spawn, render, &[re, hold]).await;
    alone(&db, &mut c, "holding", holding::spawn, hold, &[re, render]).await;

    // Each row was handled by its own worker only: the reallot and render rows were claimed (then
    // completed or failed back), and the holding row is DONE with one reply queued.
    let (state, attempts, ..) = row(&mut c, re).await;
    assert!(
        state == "DONE" || attempts >= 1,
        "reallot row: {state} {attempts}"
    );
    let (state, attempts, ..) = row(&mut c, render).await;
    assert!(
        state == "NEW" && attempts >= 1,
        "render row failed back: {state} {attempts}"
    );
    assert_eq!(row(&mut c, hold).await.0, "DONE", "holding row");
    let replies: i64 = sqlx::query_scalar("SELECT count(*) FROM outbox WHERE kind = 'wa_reply'")
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert_eq!(replies, 1, "one holding reply queued");
    drop(c);
    db.drop_schema().await;
}

/// Starts one registered worker on a table with no row of its kinds, lets it go idle, then inserts
/// a due row of `kind` by SQL (no wake reaches the worker's queue, as for rows other queues or SQL
/// enqueue) and waits until the worker claims it.
async fn late_row(db: &TestDb, c: &mut PgConnection, name: &str, kind: &str, payload: &str) {
    let (s, clock) = state(db).await;
    let task = match name {
        "outbox" => outbox::spawn(&s, s.shutdown()),
        _ => reallot::spawn(&s, s.shutdown()),
    };
    pause(c, 0.5).await;
    let id = due(c, kind, payload).await;
    let before = row(c, id).await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while row(c, id).await == before {
            pause(c, 0.05).await;
            clock.advance(Duration::from_secs(1));
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{name} worker never claimed a row inserted after it went idle"));
    s.trigger_shutdown();
    task.await.unwrap();
    pause(c, 0.5).await;
}

/// PR #672 review (Codex P1): a worker that found nothing to claim still picks up a row inserted
/// later, without an in-process wake.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idle_workers_claim_rows_inserted_later() {
    let Some(db) = full_db("late").await else {
        return;
    };
    let mut c = db.connect().await;
    late_row(&db, &mut c, "outbox", "render", "{}").await;
    late_row(
        &db,
        &mut c,
        "reallot",
        "reallot",
        r#"{"trade_id":999999,"version":1}"#,
    )
    .await;
    drop(c);
    db.drop_schema().await;
}

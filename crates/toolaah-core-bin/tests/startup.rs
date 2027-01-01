//! U2.01 startup: runtime and CPU permits (AT-NFR-19-a), readiness through `/v1/readyz`
//! (AT-NFR-8-a), port slots, the prod rule, exit codes, the unclean-restart fence and the startup
//! ack L0 (04-lld/02-w2-core-bin §1).

mod common;

use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use common::*;
use toolaah_clock::Clock;
use toolaah_core_bin::app::{self, PgMon};
use toolaah_core_bin::state::{FenceProbe, Mode, Mon, PORTS, StateBuilder, acquire, fenced};
use toolaah_db::db::MonConn;
use toolaah_ports::{ErrorCode, MODULE_PORTS, MockDb};

#[tokio::test]
async fn at_nfr_19_a() {
    for (n, want) in [(1, 1), (4, 4), (8, 8), (16, 8)] {
        assert_eq!(app::worker_threads(n), want, "cores {n}");
    }
    let clock = clock();
    let state = test_state(clock.clone());
    assert_eq!(state.cpu.solver.available_permits(), 1);
    assert_eq!(state.cpu.render.available_permits(), 1);

    let timeout = Duration::from_millis(200);
    let held = acquire(&state.cpu.render, &*clock, timeout).await.unwrap();
    let second = {
        let state = state.clone();
        let clock = clock.clone();
        tokio::spawn(async move {
            acquire(&state.cpu.render, &*clock, timeout)
                .await
                .map(|_| ())
        })
    };
    settle().await;
    assert!(
        !second.is_finished(),
        "the second acquire waits for its timeout"
    );
    clock.advance(Duration::from_millis(199));
    settle().await;
    assert!(!second.is_finished());
    clock.advance(Duration::from_millis(1));
    let err = second.await.unwrap().unwrap_err();
    assert_eq!(err.code, ErrorCode::Busy);
    assert_eq!(err.code.num(), 3004);
    drop(held);
    let _permit = acquire(&state.cpu.solver, &*clock, timeout).await.unwrap();
}

#[tokio::test]
async fn at_nfr_8_a() {
    let clock = clock();
    let app = spawn_app(startup(
        clock.clone(),
        FakeConnector::ok(FakeMon::healthy()),
        |_, _| {},
    ))
    .await;
    let s = &app.state;
    let busy = |body: &str| body.contains("\"code_num\":3001");

    // ack slot empty: 503 even with every other input good.
    set_inputs_good(s, &clock);
    let (code, body) = get(app.addr, "/v1/readyz").await;
    assert_eq!(code, 503, "ack empty");
    assert!(busy(&body), "ack empty: {body}");

    assert!(s.set_ack(Arc::new(OpenAck)));
    set_inputs_good(s, &clock);
    assert_eq!(get(app.addr, "/v1/readyz").await.0, 200, "all good");

    type Bad = Box<dyn Fn(&toolaah_core_bin::state::AppState, &toolaah_clock::FakeClock)>;
    let cases: Vec<(&str, Bad)> = vec![
        (
            "stale quorum",
            Box::new(|_, c| c.advance(Duration::from_millis(1001))),
        ),
        (
            "not streaming",
            Box::new(|s, _| s.ready.set_streaming(false)),
        ),
        ("lag 51 ms", Box::new(|s, _| s.ready.set_flush_lag_ms(51))),
        ("fenced", Box::new(|s, _| s.ready.set_fenced(true))),
        (
            "worker unhealthy",
            Box::new(|s, _| s.ready.set_unhealthy_workers(1)),
        ),
        ("db not ok", Box::new(|s, _| s.ready.set_db_ok(false))),
    ];
    for (name, bad) in cases {
        set_inputs_good(s, &clock);
        assert_eq!(
            get(app.addr, "/v1/readyz").await.0,
            200,
            "{name}: good first"
        );
        bad(s, &clock);
        let (code, body) = get(app.addr, "/v1/readyz").await;
        assert_eq!(code, 503, "{name}");
        assert!(busy(&body), "{name}: {body}");
    }

    // Lag at the 50 ms limit is still ready; no standby needed ignores streaming and lag.
    set_inputs_good(s, &clock);
    s.ready.set_flush_lag_ms(50);
    assert_eq!(get(app.addr, "/v1/readyz").await.0, 200, "lag 50 ms");
    s.ready.set_standbys_needed(0);
    s.ready.set_streaming(false);
    s.ready.set_flush_lag_ms(10_000);
    assert_eq!(
        get(app.addr, "/v1/readyz").await.0,
        200,
        "async: no standby"
    );

    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

#[tokio::test]
async fn core_bin_main_di_lib_thin_main_smoke() {
    let clock = clock();
    let app = spawn_app(startup(
        clock.clone(),
        FakeConnector::ok(FakeMon::healthy()),
        |_, _| {},
    ))
    .await;
    let (code, _) = get(app.addr, "/v1/healthz").await;
    assert_eq!(code, 200);
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

#[test]
fn prod_rejects_unset_or_mock_ports() {
    let builder = |skip: &str| {
        let mut b = StateBuilder::new(
            clock(),
            Arc::new(MockDb::new()),
            Arc::new(FakeMon::healthy()),
        );
        fill_except(&mut b, skip);
        b
    };

    let err = builder("Read").build(Mode::Prod).err().unwrap();
    assert_eq!(err.exit_code(), 4);
    assert!(err.to_string().contains("Read"), "{err}");

    let mut b = builder("");
    b.mark_mock("Tax");
    let err = b.build(Mode::Prod).err().unwrap();
    assert_eq!(err.exit_code(), 4);
    assert!(err.to_string().contains("Tax"), "{err}");

    // Every unset or mock port is listed.
    let mut b = builder("Idem");
    b.mark_mock("Read");
    let err = b.build(Mode::Prod).err().unwrap().to_string();
    assert!(err.contains("Idem") && err.contains("Read"), "{err}");

    assert!(builder("").build(Mode::Prod).is_ok(), "all set, none mock");
    assert!(
        builder("Read").build(Mode::Test).is_ok(),
        "test mode: unset"
    );
    let mut b = builder("");
    b.mark_mock("Tax");
    assert!(b.build(Mode::Test).is_ok(), "test mode: mock");
}

#[test]
fn port_slots_cover_module_ports() {
    const EXCLUDED: &[&str] = &[
        "Db",
        "SiteConfig",
        "Api",
        "Prompts",
        "Ui",
        "Deploy",
        "Ops",
        "E2e",
        "WaBridge",
    ];
    let want: Vec<&str> = MODULE_PORTS
        .iter()
        .flat_map(|(_, names)| names.iter().copied())
        .filter(|n| !EXCLUDED.contains(n))
        .collect();
    assert_eq!(PORTS, want.as_slice());
}

#[test]
fn exit_code_config_missing() {
    let status = Command::new(env!("CARGO_BIN_EXE_toolaah-core-bin"))
        .args(["--config", "/nonexistent/toolaah/site.toml"])
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(2));
}

#[test]
fn exit_code_ingest_seam() {
    let status = Command::new(env!("CARGO_BIN_EXE_toolaah-core-bin"))
        .arg("--ingest")
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(4));
}

#[tokio::test]
async fn exit_code_db_down_after_30s() {
    let clock = clock();
    let st = startup(clock.clone(), FakeConnector::down(), |_, _| {});
    let start = tokio::spawn(app::start(st));
    settle().await;
    advance(
        &clock,
        Duration::from_millis(29_900),
        Duration::from_millis(500),
    )
    .await;
    assert!(!start.is_finished(), "still retrying before 30 s");
    advance(
        &clock,
        Duration::from_millis(200),
        Duration::from_millis(100),
    )
    .await;
    eventually(|| start.is_finished()).await;
    match start.await.unwrap() {
        Ok(_) => panic!("started with the DB down"),
        Err(e) => assert_eq!(e.exit_code(), 5, "{e}"),
    }
}

#[tokio::test]
async fn fence_blocks_ready() {
    let behind = FenceProbe {
        read_only: true,
        wal_end: 100,
        standby_flush: Some(200),
    };
    assert!(fenced(&behind));
    assert!(!fenced(&FenceProbe {
        read_only: false,
        ..behind.clone()
    }));
    assert!(!fenced(&FenceProbe {
        wal_end: 200,
        ..behind.clone()
    }));
    assert!(!fenced(&FenceProbe {
        standby_flush: None,
        ..behind.clone()
    }));

    let clock = clock();
    let app = spawn_app(startup(
        clock.clone(),
        FakeConnector::ok(FakeMon::with(behind, 1)),
        |_, _| {},
    ))
    .await;
    assert!(app.state.ready.fenced());
    assert!(app.state.set_ack(Arc::new(OpenAck)));
    let r = &app.state.ready;
    r.set_db_ok(true);
    r.set_quorum_ok_at(clock.monotonic());
    r.set_streaming(true);
    r.set_flush_lag_ms(0);
    r.set_unhealthy_workers(0);
    let (code, body) = get(app.addr, "/v1/readyz").await;
    assert_eq!(code, 503);
    assert!(body.contains("\"code_num\":3001"), "{body}");
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

#[tokio::test]
async fn startup_ack_l0_recorded() {
    let clock = clock();
    let mon = FakeMon::with(
        FenceProbe {
            read_only: false,
            wal_end: 0x5000,
            standby_flush: Some(0x5000),
        },
        0x1234_5678,
    );
    let app = spawn_app(startup(clock, FakeConnector::ok(mon), |_, _| {})).await;
    assert_eq!(app.state.startup_l0(), 0x1234_5678);
    app.stop();
    assert_eq!(app.done.await.unwrap(), 0);
}

/// The prod mon handle's SQL on a real Postgres (skips without a test database).
#[tokio::test]
async fn pg_mon_reads_fence_and_l0() {
    let Some(db) = test_db("mon", &[]).await else {
        require_pg::skip("SKIP db: no test database");
        return;
    };
    let mon = PgMon::new(
        MonConn::connect_with(db.opts.clone(), clock())
            .await
            .unwrap(),
    );
    let probe = mon.fence_probe().await.unwrap();
    assert!(!probe.read_only);
    assert!(probe.wal_end > 0);
    let l0 = mon.current_wal_lsn().await.unwrap();
    assert!(l0 >= probe.wal_end);
    mon.standbys().await.unwrap();
    db.drop_schema().await;
}

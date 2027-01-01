#![cfg(all(feature = "postgres", target_os = "linux"))]
//! CR-215 (issue #1010): core recovers by itself after a Postgres-only restart.
//!
//! A throwaway `postgres:16` primary and a streaming standby (`application_name=vps`,
//! `synchronous_standby_names = 'FIRST 1 (vps)'`) run with plain `docker run` under the name
//! prefix `toolaah-cr215-<random>`; the primary is published on `127.0.0.1` with a free port
//! picked at run time and read back with `docker port`. Core boots through the real `PgConnector` in `Mode::Test` on a `SystemClock`, with `vps`
//! on `["vps"]` and 1 standby needed. After one committed `POST /v1/parties`, only the primary is
//! stopped and started again while core keeps running in this process. The test checks `/readyz`
//! 503 during the outage, a write in the outage gets no 2xx and leaves no row, `/readyz` 200 again
//! within 30 s of the primary accepting connections, the three pools serve again, and that a retry
//! with the same `Idempotency-Key` makes exactly one row: the retried outage write one, its second
//! retry and the repeated pre-restart write none. REST writes on this base only require the key
//! (no route replays by it), so the party's unique `code` is what refuses the repeats. It prints
//! `cr215:` timing lines for evidence/CR-215.
//!
//! Without Docker or the `postgres:16` image the test fails with a clear message; it never skips.
//! A drop guard removes the containers and the network on every exit path, a panic included.

mod common;

use std::io::Read;
use std::net::SocketAddr;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::*;
use sqlx::postgres::PgConnectOptions;
use sqlx::{Connection, PgConnection};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use toolaah_clock::{Clock, SystemClock};
use toolaah_core_bin::app::{PgConnector, StartConfig, Startup};
use toolaah_core_bin::config::SyncMode;
use toolaah_core_bin::state::{DepPorts, Mode, StateBuilder};
use toolaah_core_bin::workers::outbox::SeqJitter;
use toolaah_do::issue::DO_NUMBER_DEFAULT_FORMAT_KEY;
use toolaah_outbox::pg::PgOutboxStore;
use toolaah_outbox::queue::Queue;
use toolaah_ports::MockRead;

const IMAGE: &str = "postgres:16";
/// `/readyz` must be 200 again this long after the primary accepts connections.
const RECOVERY_BOUND: Duration = Duration::from_secs(30);

/// `n` random bytes from the kernel, as hex.
fn random_hex(n: usize) -> String {
    let mut buf = vec![0u8; n];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut buf))
        .expect("read /dev/urandom");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// `docker args`: success and stdout + stderr. Arguments may hold a password, so callers never
/// print them; only the output.
fn docker(args: &[&str]) -> (bool, String) {
    match Command::new("docker").args(args).output() {
        Ok(o) => (
            o.status.success(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            ),
        ),
        Err(e) => (false, format!("cannot run docker: {e}")),
    }
}

/// `docker args` that must succeed; `what` names it in the failure.
fn docker_ok(what: &str, args: &[&str]) -> String {
    let (ok, out) = docker(args);
    assert!(ok, "docker {what} failed:\n{out}");
    out
}

/// UTC wall time now, for the timing line (`date -u`, millisecond resolution).
fn utc_now() -> String {
    let o = Command::new("date")
        .args(["-u", "+%Y-%m-%dT%H:%M:%S.%3NZ"])
        .output()
        .expect("run date");
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

/// The throwaway pair; dropping it removes both containers and the network.
struct Pair {
    primary: String,
    standby: String,
    net: String,
    port: u16,
    app_pw: String,
    mon_pw: String,
}

impl Drop for Pair {
    fn drop(&mut self) {
        let _ = docker(&["rm", "-f", "-v", &self.standby, &self.primary]);
        let _ = docker(&["network", "rm", &self.net]);
    }
}

impl Pair {
    /// Starts the primary, applies every `contracts/sql` file, then the `vps` standby, and turns on
    /// `FIRST 1 (vps)`.
    fn start() -> Pair {
        let (ok, out) = docker(&["version", "--format", "{{.Server.Version}}"]);
        assert!(
            ok,
            "CR-215 pg_restart needs a working Docker (it fails, never skips):\n{out}"
        );
        let (ok, out) = docker(&["image", "inspect", "--format", "{{.Id}}", IMAGE]);
        assert!(
            ok,
            "CR-215 pg_restart needs the {IMAGE} image (docker pull {IMAGE}):\n{out}"
        );
        let prefix = format!("toolaah-cr215-{}", random_hex(6));
        let pair = Pair {
            primary: format!("{prefix}-primary"),
            standby: format!("{prefix}-standby"),
            net: format!("{prefix}-net"),
            port: 0,
            app_pw: random_hex(16),
            mon_pw: random_hex(16),
        };
        let mut pair = pair;
        // Picked now, not by Docker: `docker start` gives a `127.0.0.1::5432` mapping a new host
        // port, and core must reach the restarted primary on the one it booted with.
        let publish = format!("127.0.0.1:{}:5432", free_port());
        let su_pw = random_hex(16);
        let repl_pw = random_hex(16);
        docker_ok("network create", &["network", "create", &pair.net]);
        let su_env = format!("POSTGRES_PASSWORD={su_pw}");
        docker_ok(
            "run primary",
            &[
                "run",
                "-d",
                "--name",
                &pair.primary,
                "--network",
                &pair.net,
                "-p",
                &publish,
                "-e",
                &su_env,
                IMAGE,
                "-c",
                "wal_level=replica",
                "-c",
                "synchronous_commit=on",
                "-c",
                "wal_retrieve_retry_interval=1s",
            ],
        );
        wait_accepting(&pair.primary);
        let contracts =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql");
        let contracts = contracts.canonicalize().expect("contracts/sql");
        let roles = format!(
            "CREATE ROLE toolaah_app LOGIN PASSWORD '{}'; \
             CREATE ROLE toolaah_mon LOGIN PASSWORD '{}'; \
             CREATE ROLE toolaah_repl REPLICATION LOGIN PASSWORD '{repl_pw}'; \
             GRANT pg_monitor TO toolaah_app, toolaah_mon;",
            pair.app_pw, pair.mon_pw
        );
        psql(&pair.primary, "postgres", &roles);
        psql(&pair.primary, "postgres", "CREATE DATABASE toolaah");
        docker_ok(
            "copy contracts/sql",
            &[
                "cp",
                &format!("{}/.", contracts.display()),
                &format!("{}:/tmp/sql", pair.primary),
            ],
        );
        let apply = "set -e; for f in /tmp/sql/[0-9][0-9][0-9][0-9]_*.sql; do \
                     psql -v ON_ERROR_STOP=1 -q -U postgres -d toolaah -f \"$f\" > /dev/null; done";
        docker_ok(
            "apply contracts/sql",
            &["exec", &pair.primary, "sh", "-c", apply],
        );
        psql(
            &pair.primary,
            "toolaah",
            "INSERT INTO legal_entity (name, gstin) VALUES ('Own', '24AAAAA0000A1Z5')",
        );
        docker_ok(
            "allow replication",
            &[
                "exec",
                &pair.primary,
                "sh",
                "-c",
                "echo 'host replication toolaah_repl all scram-sha-256' >> \"$PGDATA/pg_hba.conf\"",
            ],
        );
        psql(&pair.primary, "postgres", "SELECT pg_reload_conf()");
        let standby_sh = format!(
            "set -e; until pg_isready -q -h {p}; do sleep 0.2; done; \
             rm -rf \"$PGDATA\"/*; \
             pg_basebackup -h {p} -U toolaah_repl -D \"$PGDATA\" -Fp -Xs -R -C -S vps -c fast \
               -d 'application_name=vps'; \
             chmod 700 \"$PGDATA\"; chown -R postgres:postgres \"$PGDATA\"; \
             exec gosu postgres postgres -c hot_standby=on -c wal_retrieve_retry_interval=1s",
            p = pair.primary
        );
        let repl_env = format!("PGPASSWORD={repl_pw}");
        docker_ok(
            "run standby",
            &[
                "run",
                "-d",
                "--name",
                &pair.standby,
                "--network",
                &pair.net,
                "-e",
                &repl_env,
                "--entrypoint",
                "bash",
                IMAGE,
                "-c",
                &standby_sh,
            ],
        );
        let port_out = docker_ok("port", &["port", &pair.primary, "5432/tcp"]);
        pair.port = port_out
            .lines()
            .find_map(|l| l.rsplit(':').next()?.trim().parse().ok())
            .unwrap_or_else(|| panic!("no published port in: {port_out}"));
        pair
    }

    fn url(&self, user: &str, pw: &str) -> String {
        format!("postgres://{user}:{pw}@127.0.0.1:{}/toolaah", self.port)
    }

    /// A superuser-free check connection as `toolaah_app`.
    async fn app_conn(&self) -> PgConnection {
        let opts = PgConnectOptions::new()
            .host("127.0.0.1")
            .port(self.port)
            .username("toolaah_app")
            .password(&self.app_pw)
            .database("toolaah");
        PgConnection::connect_with(&opts)
            .await
            .expect("connect as toolaah_app")
    }
}

/// A loopback port free right now.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .expect("bind a loopback port")
        .port()
}

/// `sql` through `psql` in `container` on `db`, as `postgres` over the local socket.
fn psql(container: &str, db: &str, sql: &str) -> String {
    docker_ok(
        "psql",
        &[
            "exec",
            container,
            "psql",
            "-v",
            "ON_ERROR_STOP=1",
            "-XAtq",
            "-U",
            "postgres",
            "-d",
            db,
            "-c",
            sql,
        ],
    )
}

/// Waits (bounded, 60 s) until `container` accepts connections over TCP.
fn wait_accepting(container: &str) {
    for _ in 0..300 {
        let (ok, _) = docker(&["exec", container, "pg_isready", "-q", "-h", "127.0.0.1"]);
        if ok {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("{container} did not accept connections within 60 s");
}

/// One HTTP/1.1 request; status and body. A refused or broken connection is status 0.
async fn send(
    addr: SocketAddr,
    method: &str,
    path: &str,
    key: Option<&str>,
    body: &str,
) -> (u16, String) {
    let Ok(mut s) = TcpStream::connect(addr).await else {
        return (0, String::new());
    };
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: test\r\nConnection: close\r\n");
    if let Some(k) = key {
        req += &format!(
            "Idempotency-Key: {k}\r\nX-Source: ui\r\nX-Actor: ui\r\nContent-Type: application/json\r\n"
        );
    }
    req += &format!("Content-Length: {}\r\n\r\n{body}", body.len());
    if s.write_all(req.as_bytes()).await.is_err() {
        return (0, String::new());
    }
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf).await;
    let text = String::from_utf8_lossy(&buf).into_owned();
    let status = text
        .split(' ')
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    let body = text
        .split_once("\r\n\r\n")
        .map_or("", |(_, b)| b)
        .to_owned();
    (status, body)
}

async fn readyz(addr: SocketAddr) -> u16 {
    send(addr, "GET", "/v1/readyz", None, "").await.0
}

/// A `PartyCreate` for party `code` on legal entity `le`.
fn party_body(code: &str, le: i64) -> String {
    format!(
        r#"{{"code":"{code}","display_name":"{code} Ltd","legal_entity_id":{le},"tds_rate_bp":10,"roles":["client"]}}"#
    )
}

/// Rows of party `code`.
async fn parties(c: &mut PgConnection, code: &str) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM party WHERE code = $1")
        .bind(code)
        .fetch_one(c)
        .await
        .expect("count parties")
}

/// Polls `f` every 100 ms on `clock` until it holds or `bound` passes; whether it held.
async fn until<F, Fut>(clock: &SystemClock, bound: Duration, mut f: F) -> bool
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let start = clock.monotonic();
    loop {
        if f().await {
            return true;
        }
        let now = clock.monotonic();
        if now.as_duration().saturating_sub(start.as_duration()) >= bound {
            return false;
        }
        clock
            .sleep_until(now.checked_add(Duration::from_millis(100)).unwrap_or(now))
            .await;
    }
}

fn ms_since(clock: &SystemClock, at: toolaah_clock::Mono) -> u128 {
    clock
        .monotonic()
        .as_duration()
        .saturating_sub(at.as_duration())
        .as_millis()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pg_restart_core_recovers_without_restart() {
    let pair = Pair::start();
    let clock = Arc::new(SystemClock::new());
    let dyn_clock: Arc<dyn Clock> = clock.clone();

    // Sync replication only once `vps` streams, so the schema above commits without it.
    let mut c = pair.app_conn().await;
    let streaming = until(&clock, Duration::from_secs(60), || {
        let primary = pair.primary.clone();
        async move {
            tokio::task::spawn_blocking(move || {
                psql(&primary, "postgres", "SELECT count(*) FROM pg_stat_replication WHERE application_name = 'vps' AND state = 'streaming'")
                    .trim()
                    == "1"
            })
            .await
            .unwrap_or(false)
        }
    })
    .await;
    assert!(
        streaming,
        "the vps standby never streamed; its log:\n{}",
        docker(&["logs", "--tail", "40", &pair.standby]).1
    );
    psql(
        &pair.primary,
        "postgres",
        "ALTER SYSTEM SET synchronous_standby_names = 'FIRST 1 (vps)'",
    );
    psql(&pair.primary, "postgres", "SELECT pg_reload_conf()");

    let le: i64 = sqlx::query_scalar("SELECT id FROM legal_entity WHERE name = 'Own'")
        .fetch_one(&mut c)
        .await
        .expect("legal entity");
    let mut settings = MapSettings::issuer("1");
    settings
        .0
        .insert(DO_NUMBER_DEFAULT_FORMAT_KEY, "\"{inv_no}\"");
    let outbox_pool = sqlx::postgres::PgPoolOptions::new()
        .connect_lazy(&pair.url("toolaah_app", &pair.app_pw))
        .expect("outbox pool");
    let config = StartConfig {
        db_url: pair.url("toolaah_app", &pair.app_pw),
        mon_url: pair.url("toolaah_mon", &pair.mon_pw),
        standbys_needed: 1,
        sync_mode: SyncMode::Vps,
        sync_standbys: vec!["vps".into()],
        ..config()
    };
    let app = spawn_app(Startup {
        mode: Mode::Test,
        clock: dyn_clock.clone(),
        config,
        connector: Arc::new(PgConnector::new(dyn_clock.clone())),
        deps: Some(DepPorts {
            settings: Arc::new(settings),
            outbox: Arc::new(Queue::new(
                Arc::new(PgOutboxStore::new(outbox_pool)),
                dyn_clock.clone(),
                Arc::new(SeqJitter::new(0)),
            )),
            ledger: Arc::new(SeqLedger::default()),
        }),
        wire_extra: Some(Box::new(|b: &mut StateBuilder, _: &_| {
            b.set_read(Arc::new(MockRead::new()));
            b.mark_mock("Read");
        })),
    })
    .await;
    let addr = app.addr;
    let pg = app.state.pg.clone().expect("PgConnector hands its PgDb on");

    // 1. Ready, one committed write, and an idle connection in every pool.
    assert!(
        until(&clock, Duration::from_secs(30), || async {
            readyz(addr).await == 200
        })
        .await,
        "/readyz never became 200 before the restart"
    );
    let before = party_body("CR215A", le);
    let outage = party_body("CR215B", le);
    let (st, res) = send(addr, "POST", "/v1/parties", Some("cr215-before"), &before).await;
    assert_eq!(st, 201, "pre-restart write: {res}");
    assert_eq!(parties(&mut c, "CR215A").await, 1);
    for pool in [pg.writes(), pg.reads(), pg.outbox()] {
        sqlx::query("SELECT 1")
            .execute(pool)
            .await
            .expect("pool before the restart");
    }
    drop(c);

    // 2. Stop the primary only; core keeps running.
    let t_stop = utc_now();
    let stopped_at = clock.monotonic();
    let primary = pair.primary.clone();
    tokio::task::spawn_blocking(move || docker_ok("stop primary", &["stop", &primary]))
        .await
        .expect("stop");
    let seen = Mutex::new(Vec::new());
    assert!(
        until(&clock, Duration::from_secs(10), || async {
            let s = readyz(addr).await;
            seen.lock().expect("seen").push(s);
            s == 503
        })
        .await,
        "/readyz never went 503 while the primary was stopped: {seen:?}"
    );
    let t_503 = utc_now();
    let ms_to_503 = ms_since(&clock, stopped_at);
    let (outage_st, outage_res) =
        send(addr, "POST", "/v1/parties", Some("cr215-outage"), &outage).await;
    assert!(
        !(200..300).contains(&outage_st),
        "a write during the outage got {outage_st}: {outage_res}"
    );
    let readyz_outage = readyz(addr).await;
    assert_eq!(readyz_outage, 503, "/readyz during the outage");

    // 3. Start it again and time the recovery from when it accepts connections.
    let primary = pair.primary.clone();
    tokio::task::spawn_blocking(move || {
        docker_ok("start primary", &["start", &primary]);
        wait_accepting(&primary);
    })
    .await
    .expect("start");
    let t_accept = utc_now();
    let accepted_at = clock.monotonic();
    let seen = Mutex::new(Vec::new());
    let recovered = until(&clock, RECOVERY_BOUND, || async {
        let s = readyz(addr).await;
        let mut seen = seen.lock().expect("seen");
        if seen.last() != Some(&s) {
            seen.push(s);
        }
        s == 200
    })
    .await;
    let recovery_ms = ms_since(&clock, accepted_at);
    let t_ready = utc_now();
    assert!(
        recovered,
        "/readyz was not 200 again within {} s of the primary accepting connections \
         (statuses seen: {seen:?})",
        RECOVERY_BOUND.as_secs()
    );
    println!(
        "cr215: primary_stopped={t_stop} readyz_503_at={t_503} ({ms_to_503} ms after stop) \
         outage_write_status={outage_st} readyz_during_outage={readyz_outage} \
         primary_accepting={t_accept} readyz_200_at={t_ready} recovery_ms={recovery_ms}"
    );

    // 4. Pools, rows and idempotency after the restart, with no core restart.
    for (name, pool) in [
        ("writes", pg.writes()),
        ("reads", pg.reads()),
        ("outbox", pg.outbox()),
    ] {
        sqlx::query("SELECT 1")
            .execute(pool)
            .await
            .unwrap_or_else(|e| panic!("{name} pool after the restart: {e}"));
    }
    let mut c = pair.app_conn().await;
    assert_eq!(
        parties(&mut c, "CR215A").await,
        1,
        "the pre-restart row is kept"
    );
    assert_eq!(
        parties(&mut c, "CR215B").await,
        0,
        "the outage write left no row"
    );
    let (st, res) = send(addr, "POST", "/v1/parties", Some("cr215-outage"), &outage).await;
    assert_eq!(st, 201, "retried outage write: {res}");
    assert_eq!(
        parties(&mut c, "CR215B").await,
        1,
        "the retried outage write made one row"
    );
    let (again, res) = send(addr, "POST", "/v1/parties", Some("cr215-outage"), &outage).await;
    assert_ne!(again, 201, "a second retry of the outage write: {res}");
    assert_eq!(
        parties(&mut c, "CR215B").await,
        1,
        "a second retry adds no row"
    );
    let (repeat, res) = send(addr, "POST", "/v1/parties", Some("cr215-before"), &before).await;
    assert_ne!(repeat, 201, "the repeated pre-restart write: {res}");
    assert_eq!(
        parties(&mut c, "CR215A").await,
        1,
        "the repeated pre-restart write adds no row"
    );
    println!(
        "cr215: after recovery: outage retry 201, its second retry {again}, pre-restart repeat {repeat}"
    );
    assert!(app.state.is_ready(), "still ready at the end");
    drop(c);

    app.stop();
    assert_eq!(app.done.await.expect("app task"), 0);
    drop(pair);
}

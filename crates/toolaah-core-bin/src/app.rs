#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! M37 start-up, wiring and shutdown (04-lld/02-w2-core-bin §0-1, §4).
//!
//! `main` builds `SystemClock` and calls [`run`]. With the cargo feature `test-clock` it also
//! builds a `FakeClock` at the system wall time and calls `run_test_clock` instead, which runs
//! like [`run`] but, when the loaded `site.toml` has `site = "test"`, runs on that `FakeClock` (or,
//! with `TOOLAAH_TEST_REAL_CLOCK=1`, on `SystemClock`: step 3) and serves `POST /v1/test/clock`
//! through `start_test_stack` (CR-120, CR-129, CR-183). Modes: serve (default),
//! `--ingest` (M28 stdio child) and `--healthcheck` (CR-214: one `GET /readyz` on
//! `127.0.0.1:8080`, see `healthcheck`, dispatched before any config is read). The binary runs
//! [`Mode::Prod`], with one exception: a `test-clock` build whose `site.toml` has
//! `site = "test"` boots the test stack in [`Mode::Test`] through `start_test_stack` (CR-129,
//! D-609; step 7a). Every other build and site is
//! [`Mode::Prod`] and exits 4 on an unset slot. Tests call [`start`] in [`Mode::Test`] with a
//! `FakeClock` and injected config values, connector and dependency ports.
//!
//! Runtime: tokio multi-thread with [`worker_threads`] = min(cores, 8) and the default blocking
//! pool. Start-up order; each step fails fast with its exit code and nothing is served before
//! step 10:
//! 1. config: [`load_config`] calls `config::load`; a failure exits 2 with the loader's key and
//!    rule. `[http] port` is required (`http.port: required`, no default) and is bound on
//!    `0.0.0.0`; `db.sync_mode` `async` needs 0 standbys, `vps` 1, `single_node` (the explicit
//!    PC-only opt-in, CR-205) 0, and `any1` / `any2` exit 2 (`db.sync_mode: reserved`). Nothing
//!    picks `single_node` or `async` unless `site.toml` names it. `db.sync_mode` and
//!    `db.sync_standbys` are kept as `StartConfig.sync_mode` / `sync_standbys`. A `db.url` without
//!    `://` exits 2 (`db.url: format`). The `[ai_adapter] url`, when present, is kept unchanged as
//!    `StartConfig.ai_adapter_url`.
//! 2. secrets: `secrets::load` reads both password files; a failure exits 3 with its text. The
//!    pool URL is `db.url` with `<user>:<password_file>` as userinfo (user `toolaah_app` when the
//!    URL names none); the mon URL is `db.url` with userinfo `toolaah_mon:<mon_password_file>`.
//!    Host, port, database and query are kept, passwords are percent-encoded, and neither one is
//!    printed: `StartConfig`'s `Debug` masks them and `PgConnector` scrubs its errors.
//! 3. clock: the injected `Clock` goes into `AppState.clock`. With `test-clock` and `site = "test"`
//!    it is the `FakeClock` built in `main`, the same one `/v1/test/clock` moves. There the api's
//!    `wa_outbox` long-poll alone waits on `main`'s `sys` (`SystemClock`) instead, since a long-poll
//!    wait is I/O wait, not business time (CR-163, D-643); its queue stays on the `FakeClock`.
//!    Opt-in (CR-183, D-663): with the core env `TOOLAAH_TEST_REAL_CLOCK` exactly `1`
//!    (`REAL_CLOCK_ENV`, read only in a `test-clock` build with `site = "test"`), the state clock
//!    is `sys` instead (`test_stack_clock`), so `AppState.clock`, `Deps.clock`, the `PgConnector`
//!    and every worker run on real time; the boot keeps [`Mode::Test`] and its wiring and prints
//!    `toolaah-core-bin: WARN clock: TOOLAAH_TEST_REAL_CLOCK=1, the test stack runs on the real
//!    SystemClock; POST /v1/test/clock has no effect on it`. Unset or any other value: the
//!    `FakeClock` as above.
//! 4. DB: pool classes 8/6/2 through `toolaah-db` plus one non-pool `toolaah_mon` connection;
//!    retried while down, exit 5 once 30 s have passed on `Clock`. No statement timeout is set.
//!    `PgConnector` sets `DbConfig.standbys_needed` from `StartConfig.standbys_needed`, so 0
//!    skips the quorum pre-check (CR-205); the standby probed stays `vps`.
//! 5. unclean-restart fence (ADR-018): read-only with WAL end behind the highest standby flush
//!    marks the node fenced. With a `PgDb` handle, the M06 `Units` snapshot is then read once on
//!    its reads pool (CR-085 `PgUnits::load`) for `Deps.units`; a failed read exits 5.
//! 6. settings snapshot: injected `DepPorts` are used as given. Without them (the binary always),
//!    `deps_prod::prod_deps` builds them from the `PgDb` handle (the test stack: step 7a's ledger
//!    rule): the M02 ledger first (`PgLedger`), then the M04 `SettingsStore` snapshot loaded once
//!    (a failed load exits 5) and the M21 outbox. No `PgDb` handle and no injected `DepPorts`
//!    exits 4.
//! 7. `Deps`, `wire_all` over the generated registry, then `build(mode)`: in prod any unset or
//!    mock port slot exits 4. Before `wire_all`, a set `StartConfig.ai_adapter_url` is handed to
//!    the builder with `set_ai_adapter_url`, so `wire/wa_flow.rs` can set `AiAdapter` (CR-156),
//!    and `StartConfig.sync_mode` / `sync_standbys` with `set_sync`, so the `ack_gate` worker gates
//!    on the configured mode (CR-205).
//!
//!    7a. Test stack only (`test-clock` and `site = "test"`, CR-129): step 6 without injected
//!    `DepPorts` uses `deps_prod::prod_ledger` when it returns a ledger, else the marked M02 double
//!    `test_mode::TestStackLedger` (D-608 / CR-128: a build without `postgres`) with the line
//!    `toolaah-core-bin: WARN ledger (M02): test-stack test double in use (<why>)`, then
//!    `deps_prod::prod_deps_with`. After `build(Mode::Test)`, `test_mode::fill_placeholders` gives
//!    each still-unset slot of `test_mode::PLACEHOLDER_PORTS` a placeholder that answers 503
//!    `3004` `port <name> not wired in the test stack`; a set slot is never replaced and any other
//!    unset slot exits 4. One line per filled name, in `PORTS` order, then one for the api
//!    `wa_outbox` seam only when it gets the placeholder (no `PgDb` handle, CR-144):
//!    `toolaah-core-bin: WARN port <name> not wired in the test stack; placeholder answers 503`.
//!    Last, only while no bridge token file loads, `toolaah-core-bin: WARN port bridge_auth not
//!    wired in the test stack; left unset, /wa/* and /asks/* answer 401`: `bridge_auth` gets no
//!    placeholder.
//! 8. startup ack L0 = `pg_current_wal_lsn()` on the mon connection, kept in `AppState`.
//! 9. `spawn_all` over the generated worker registry.
//! 10. bind: `toolaah-api`'s router with its own edge stack (LoadShed -> ConcurrencyLimit(64) ->
//!     deadline). Its `Db` is a wrapper whose `quorum_probe` applies the readiness rule, so
//!     `/v1/readyz` is 200 only when `AppState::is_ready`, else 503 problem 3001. Plus the route
//!     `GET /v1/reports/pending-delivery` (CR-073): `wire::pending_delivery::routes` over the
//!     report slot inside its own `edge::wrap` (same layers and body cap, a separate 64 limiter),
//!     mounted at that path only; an unset slot answers 503 `3004`. And the five invoice routes
//!     (CR-116, `wire::invoice::PATHS`): `wire::invoice::routes` over the invoice slot, nested
//!     under `/v1` inside a third `edge::wrap`, with the api's `bridge_auth` or, without one, a
//!     `BridgeAuth` that refuses every bearer (so `/v1/wa/invoices/confirm` is 401); an unset
//!     slot answers 503 `3004` on those paths. And the seven notes routes (CR-119,
//!     `wire::notes::PATHS`: qty-cut, settlements list/get, notes list/get/edit/cancel):
//!     `wire::notes::router` over the core state inside a fourth `edge::wrap`, with the api's
//!     `bridge_auth` or, without one, a `BridgeAuth` that refuses every bearer (D-602c); an unset
//!     M38 slot answers 503 `3004` (until CR-122). And `GET /v1/vaults` (CR-164,
//!     `wire::vaults::PATHS`): `wire::vaults::router` over the core state inside a fifth
//!     `edge::wrap`, the vaults from `AppState.pg`; without a `PgDb` it answers 503 `3004`.
//!     And `POST /v1/ops/outbox/requeue` (CR-168, `wire::admin::PATHS`) in a sixth `edge::wrap`.
//!     And the contacts and send-switch routes (CR-201, `wire::contacts::PATHS`:
//!     `GET`/`POST`/`PATCH`/`DELETE /v1/parties/{id}/contacts`, `PATCH /v1/parties/{id}/send-switch`):
//!     `wire::contacts::routes` over the contacts slot inside a seventh `edge::wrap`, always with
//!     `NoBridge` (so `X-Source: wa` and any bearer are 401 / 1005); an unset slot answers 503 `3004`.
//!     And `PUT /v1/wa/media/{sha256}` (CR-177, `wire::wa_media::PATHS`), the bridge's WA file
//!     upload, mounted **without** `edge::wrap`: its fixed 512 KB body cap (`edge::BODY_LIMIT`)
//!     would refuse files up to 10 MB, so `wire::wa_media::router` does its own bearer check (the
//!     api's `bridge_auth` or one that refuses every bearer), 10 MB body cap and 2-upload limit.
//!     [`router`] builds all of this and [`start`]
//!     serves it. CR-144: the api's `bridge_auth` is `bridge::BridgeToken` from
//!     `/run/secrets/core_bridge_token`, read once; a missing or empty file leaves it unset, so
//!     `/wa/*` and `/asks/*` answer 401. Its `wa_outbox` is `bridge::outbox_from` with a `PgDb`
//!     handle, its queue on the state's `Clock` and its long-poll wait on the wait clock: `sys` in
//!     the test stack (step 3), else the state's `Clock`, which in prod is `SystemClock`. `WaFlow` is still unset, so a correct bearer on `/wa/*` gets 503 `3004`.
//!     CR-093: every `edge::wrap` instance ends with the
//!     source-trust layer, so `X-Source: wa` needs the bridge bearer. When
//!     the api state has `bridge_auth`, the final router goes through `edge::with_source_auth`
//!     with a `SourceAuth` that delegates to it; without one (no token file loaded) nothing is
//!     injected and every `X-Source: wa` request is 401 (evidence/CR-093/defects.md).
//!     CR-120: only with the cargo feature `test-clock` and `site = "test"`, `start_test_clock`
//!     (and `start_test_stack`) also mounts `wire::test_clock::routes` at `POST /v1/test/clock`,
//!     after the source-auth injection and outside every `edge::wrap` (no `X-Source`, idempotency
//!     or edge limit). A default build, or any other site, has no such route (404). With
//!     `TOOLAAH_TEST_REAL_CLOCK=1` (step 3, CR-183) the route stays mounted over the `FakeClock`
//!     and answers 200, but that clock is no longer the state clock, so it moves nothing the app
//!     reads.
//!
//! CR-179 (D-659) latency rows (`metric_latency`, µs). [`api_state`] wraps three api seams, each
//! stamping `Clock::monotonic` µs on the state's clock into the process-wide
//! `toolaah_metrics::metrics::STAMPS` book; results always pass through unchanged:
//! - `wa_flow` in a [`StampWaFlow`]: **t2** on entry and **t3** when the inner `inbound` returns
//!   `Accepted` (classify, which runs the code parser, is its last step), recorded with "file"
//!   (`media_ref` present) under the msg id. A `Replay` or an `Err` records nothing.
//!   `wire/wa_flow.rs` records t4 (AI out) and t5 (reply enqueued).
//! - the `bridge::outbox_from` `wa_outbox` in a [`StampOutboxSource`]: `outbox()` stamps **t6** for
//!   each handed-out item in the book. `ack` runs the inner ack first; only on `Ok` and for an id in
//!   the book whose message is still there, it takes both out and writes one row: **t0**, **t1**,
//!   **t7** from the ack body as Unix µs, t2..t6 from the book, t4 = t3 when no AI call was made,
//!   `path` `file` / `cloud` (t4 from an AI call) / `code`, `outcome` `ok`. Core points are kept
//!   non-decreasing (t2 <= t3 <= t4 <= t5 <= t6): a point below an earlier one is `None`. So one
//!   message writes one row; a later ack for it, the 👀 reaction and any id not in the book
//!   (holding replies, ask questions, other workers) write nothing.
//! - `trade_service` in a [`StampTrades`]: `create` and `edit` only stamp **t2** on entry and
//!   **t5** when the inner call returns, and write one `ui_save` row with t6 = t_commit = t5 and
//!   `outcome` `ok` / `error`; on `Ok` the book gets (trade id, version) -> t_commit for the
//!   `reallot` worker. Other methods pass through.
//!   CR-185: after the inner `create`, `edit`, `side_fix`, `total` or `more` returns `Ok` (its
//!   COMMIT done, the `reallot` row visible), `notify_one` on the process-wide
//!   `workers::reallot::REALLOT_WAKE` (`with_wake` swaps it in tests); never before the inner call
//!   returns, never on an `Err`. `fix` and `cancel` stay pass-through.
//!
//! Failure rule: every row goes through the `Metrics` slot in a detached `tokio::spawn`
//! ([`write_latency`]) after the business call has returned, never inside a txn, a lock or before
//! the response. An unset slot writes nothing and logs nothing; an `Err` logs one line
//! `toolaah-core-bin: metrics: <path> row not written: <error code>`.
//!
//! Exit codes: 0 clean stop, 1 runtime or bind failure, 2 config, 3 secrets, 4 wiring (or
//! `--ingest` while M28's `serve_stdio()` is missing), 5 DB.
//!
//! Shutdown (SIGTERM on unix, Ctrl-C everywhere, or a test): stop accepting -> cancel AI/parse
//! tasks (never a task inside COMMIT) -> drain HTTP <= 10 s -> await detached COMMITs <= 20 s ->
//! `Idem::release_own(pairs)` -> exit 0. All waits are on `Clock`. A27 form only: the pairs are the
//! `(key, attempt_id)` of the cancelled claim tasks, capped at 64; a `release_own` error is logged
//! and the exit code stays 0.

use std::fmt;
use std::future::Future;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use sqlx::{Connection, PgConnection};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, Notify};
use tokio::task::JoinHandle;
use toolaah_api::edge::SourceAuth;
use toolaah_api::routes::wa::{BridgeAuth, WaOutboxSource};
use toolaah_clock::{Clock, Mono};
#[cfg(feature = "test-clock")]
use toolaah_clock::FakeClock;
#[cfg(feature = "postgres")]
use toolaah_commodity::pg::PgUnits;
use toolaah_commodity::units::CommodityUnits;
use toolaah_db::db::{DbConfig, PgDb};
use toolaah_metrics::metrics::{
    MsgStamps, ReplyStamps, STAMPS, StampBook, mono_micros, utc_micros,
};
use toolaah_ports::{
    Db, Error, ErrorCode, InboundAck, LatencyRow, Metrics, Side, Trade, TradeCreate, TradePatch,
    TradeService, Tx, UtcTime, WaAck, WaFlow, WaInbound, WaOutboxPage, WriteCtx,
};
use toolaah_types::{Money, OutboxId, TradeId, Version};

// The M03 `Idem` is wired in `wire/trades.rs` only with the `postgres` feature (CR-108); linked here
// so a build without it still uses the crate (CR-039).
use toolaah_idem as _;

use crate::config::{StartupError, SyncMode};
use crate::state::{
    AppState, BoxFut, DepPorts, Deps, FenceProbe, Mode, Mon, Standby, StartError, StateBuilder,
    fenced,
};
use crate::workers::reallot::REALLOT_WAKE;

/// DB down longer than this at start-up exits 5 (04-lld/02-w2-core-bin §1 step 4).
pub const DB_DOWN_LIMIT: Duration = Duration::from_secs(30);
/// Pause between DB connect attempts.
pub const DB_RETRY: Duration = Duration::from_secs(1);
/// HTTP drain cap at shutdown.
pub const DRAIN: Duration = Duration::from_secs(10);
/// Detached COMMIT wait cap at shutdown.
pub const COMMIT_WAIT: Duration = Duration::from_secs(20);

/// Tokio worker threads for `cores` available cores: min(cores, 8), at least 1 (NFR-19).
pub fn worker_threads(cores: usize) -> usize {
    cores.clamp(1, 8)
}

/// Config values start-up needs, from `site.toml` and the secret files ([`load_config`]).
/// `Debug` prints the URLs with their passwords as `***`.
#[derive(Clone)]
pub struct StartConfig {
    /// `toolaah_app` URL for the pool classes.
    pub db_url: String,
    /// `toolaah_mon` URL for the dedicated connection.
    pub mon_url: String,
    /// HTTP listen address.
    pub listen: SocketAddr,
    /// Standbys `db.sync_mode` needs (0 for `async` and `single_node`, 1 for `vps`).
    pub standbys_needed: u8,
    /// `db.sync_mode`, for the `ack_gate` worker (CR-205).
    pub sync_mode: SyncMode,
    /// `db.sync_standbys`, for the `ack_gate` worker (CR-205).
    pub sync_standbys: Vec<String>,
    /// The `[ai_adapter] url` from `site.toml`, or `None` when that table is absent.
    pub ai_adapter_url: Option<String>,
}

impl fmt::Debug for StartConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StartConfig")
            .field("db_url", &masked(&self.db_url))
            .field("mon_url", &masked(&self.mon_url))
            .field("listen", &self.listen)
            .field("standbys_needed", &self.standbys_needed)
            .field("sync_mode", &self.sync_mode)
            .field("sync_standbys", &self.sync_standbys)
            .field("ai_adapter_url", &self.ai_adapter_url.as_deref().map(masked))
            .finish()
    }
}

/// `url` with the password in its userinfo replaced by `***`.
fn masked(url: &str) -> String {
    match url_password(url) {
        Some((at, pw)) => format!("{}***{}", &url[..at], &url[at + pw.len()..]),
        None => url.to_string(),
    }
}

/// The byte offset and text of the (still encoded) password in `url`'s userinfo, if any.
fn url_password(url: &str) -> Option<(usize, &str)> {
    let start = url.find("://")? + 3;
    let rest = &url[start..];
    let auth = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let userinfo = &auth[..auth.rfind('@')?];
    let colon = userinfo.find(':')?;
    Some((start + colon + 1, &userinfo[colon + 1..]))
}

/// RFC 3986 percent-encoding: every byte outside `A-Z a-z 0-9 - . _ ~` becomes `%XX`.
fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Reverses [`pct_encode`]; a malformed escape is kept as written.
fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = b
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b[i], hex) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// What a successful DB step yields.
pub struct Connected {
    /// M01 pool classes.
    pub db: Arc<dyn Db>,
    /// The same `PgDb` as `db` when it is Postgres (prod); `None` for a `MockDb` connector.
    pub pg: Option<Arc<PgDb>>,
    /// The dedicated mon connection.
    pub mon: Arc<dyn Mon>,
}

/// Opens the DB pools and the mon connection (step 4); one attempt per call.
pub trait Connector: Send + Sync {
    /// One connect attempt.
    fn connect<'a>(&'a self, cfg: &'a StartConfig) -> BoxFut<'a, Connected>;
}

/// Wiring a test adds after the registry's wire files.
pub type WireExtra = Box<dyn FnOnce(&mut StateBuilder, &Deps) + Send>;

/// Start-up collaborators: prod builds them in [`run`], tests inject them.
pub struct Startup {
    /// Prod or test.
    pub mode: Mode,
    /// The only time source.
    pub clock: Arc<dyn Clock>,
    /// Config values (step 1 output).
    pub config: StartConfig,
    /// DB and mon connector.
    pub connector: Arc<dyn Connector>,
    /// Settings, outbox and ledger impls for `Deps`. `None` builds the prod deps from the `PgDb`
    /// (`deps_prod::prod_deps`, over the M02 `PgLedger`): the settings snapshot is loaded once and
    /// a failed load exits 5, and no `PgDb` handle exits 4.
    pub deps: Option<DepPorts>,
    /// Test wiring run after `wire_all`.
    pub wire_extra: Option<WireExtra>,
}

/// The running HTTP server task.
pub struct Http {
    done: JoinHandle<()>,
}

impl Http {
    /// Wraps the task serving HTTP; it ends when every connection has closed.
    pub fn new(done: JoinHandle<()>) -> Http {
        Http { done }
    }

    /// Waits for the drain until `deadline` on `clock`, then drops what is left.
    async fn drain(mut self, clock: &dyn Clock, deadline: Mono) {
        tokio::select! {
            _ = &mut self.done => {}
            () = clock.sleep_until(deadline) => {
                eprintln!("toolaah-core-bin: HTTP drain cut at {} s", DRAIN.as_secs());
                self.done.abort();
            }
        }
    }
}

/// A started app (steps 3-10 done), serving until shutdown.
pub struct App {
    state: AppState,
    addr: SocketAddr,
    http: Http,
}

impl App {
    /// The bound address.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The shared state.
    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// Serves until shutdown is triggered, then stops in order; the exit code.
    pub async fn run(self) -> u8 {
        self.state.shutdown().wait().await;
        graceful_stop(&self.state, self.http).await
    }
}

/// Process entry: `args` as from `std::env::args()`, `clock` built by `main`.
pub fn run(args: impl IntoIterator<Item = String>, clock: impl Clock + 'static) -> ExitCode {
    let args: Vec<String> = args.into_iter().skip(1).collect();
    if args == ["--healthcheck"] {
        return crate::healthcheck::run();
    }
    exit_code(run_prod(&args, Arc::new(clock)))
}

/// [`run`] for a `test-clock` build (CR-120): `sys` and `fake` both built by `main`. With
/// `site = "test"` the app runs on `fake` and serves `POST /v1/test/clock` over it
/// ([`start_test_clock`]), and the `wa_outbox` long-poll waits on `sys` (CR-163). With
/// [`REAL_CLOCK_ENV`] set to exactly `1` the app runs on `sys` instead and the route still moves
/// only `fake` ([`test_stack_clock`], CR-183, D-663). Any other site ignores the env and runs on
/// `sys` exactly as [`run`] does.
#[cfg(feature = "test-clock")]
pub fn run_test_clock(
    args: impl IntoIterator<Item = String>,
    sys: impl Clock + 'static,
    fake: FakeClock,
) -> ExitCode {
    let args: Vec<String> = args.into_iter().skip(1).collect();
    if args == ["--healthcheck"] {
        return crate::healthcheck::run();
    }
    exit_code(run_test_clock_prod(&args, Arc::new(sys), fake))
}

/// CR-183 (D-663): the core env that opts a `site = "test"` boot into the real clock.
#[cfg(feature = "test-clock")]
pub const REAL_CLOCK_ENV: &str = "TOOLAAH_TEST_REAL_CLOCK";

/// The state clock of a `site = "test"` boot, `env` being the [`REAL_CLOCK_ENV`] value (CR-183,
/// D-663): `sys` (`main`'s `SystemClock`) only when it is exactly `1`, else `fake`, the
/// `FakeClock` that `/v1/test/clock` moves. It reads no process env itself.
#[cfg(feature = "test-clock")]
pub fn test_stack_clock(
    env: Option<&str>,
    sys: Arc<dyn Clock>,
    fake: &FakeClock,
) -> Arc<dyn Clock> {
    if env == Some("1") {
        sys
    } else {
        Arc::new(fake.clone())
    }
}

/// The process exit code for a run's result; an error is printed first.
fn exit_code(res: Result<(), StartError>) -> ExitCode {
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("toolaah-core-bin: {e}");
            ExitCode::from(e.exit_code())
        }
    }
}

fn run_prod(args: &[String], clock: Arc<dyn Clock>) -> Result<(), StartError> {
    let config = load_config(config_path(args)?)?;
    serve_prod(clock, config, Mode::Prod, start)
}

#[cfg(feature = "test-clock")]
fn run_test_clock_prod(
    args: &[String],
    sys: Arc<dyn Clock>,
    fake: FakeClock,
) -> Result<(), StartError> {
    let (config, site) = load_site_config(config_path(args)?)?;
    if site != "test" {
        return serve_prod(sys, config, Mode::Prod, start);
    }
    let env = std::env::var(REAL_CLOCK_ENV).ok();
    let clock = test_stack_clock(env.as_deref(), sys.clone(), &fake);
    if env.as_deref() == Some("1") {
        eprintln!(
            "toolaah-core-bin: WARN clock: {REAL_CLOCK_ENV}=1, the test stack runs on the real \
             SystemClock; POST /v1/test/clock has no effect on it"
        );
    }
    serve_prod(clock, config, Mode::Test, move |st| {
        start_test_stack_on(st, "test", fake, sys)
    })
}

/// The `--config <path>` of `args`; `--ingest` exits 4 and anything else is the usage (exit 2).
/// `--healthcheck` alone never gets here: [`run`] and `run_test_clock` dispatch it first.
fn config_path(args: &[String]) -> Result<&Path, StartError> {
    match args {
        [flag] if flag == "--ingest" => Err(StartError::new(
            4,
            "--ingest: M28 serve_stdio() is not present on this base (toolaah-ingest)",
        )),
        [flag, path] if flag == "--config" => Ok(Path::new(path)),
        _ => Err(StartError::new(
            2,
            "usage: toolaah-core-bin --config <site.toml> | --ingest | --healthcheck",
        )),
    }
}

/// The prod runtime: `start_app` over a `Startup` in `mode` ([`Mode::Prod`], or [`Mode::Test`] for
/// the test stack only) on `clock` and `config`, served until SIGTERM or Ctrl-C.
fn serve_prod<F, Fut>(
    clock: Arc<dyn Clock>,
    config: StartConfig,
    mode: Mode,
    start_app: F,
) -> Result<(), StartError>
where
    F: FnOnce(Startup) -> Fut,
    Fut: Future<Output = Result<App, StartError>>,
{
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(worker_threads(cores))
        .enable_all()
        .build()
        .map_err(|e| StartError::new(1, format!("tokio runtime: {e}")))?;
    rt.block_on(async move {
        let app = start_app(Startup {
            mode,
            clock: clock.clone(),
            config,
            connector: Arc::new(PgConnector::new(clock)),
            deps: None,
            wire_extra: None,
        })
        .await?;
        let state = app.state().clone();
        tokio::spawn(async move {
            os_signal().await;
            state.trigger_shutdown();
        });
        app.run().await;
        Ok(())
    })
}

/// Steps 1 and 2: `config::load` (exit 2), `secrets::load` (exit 3), then the `StartConfig`
/// mapping in the module doc. Every error text is the loader's own, without a file value.
pub fn load_config(path: &Path) -> Result<StartConfig, StartError> {
    load_site_config(path).map(|(config, _)| config)
}

/// [`load_config`] plus the loaded `site` value, which `run_test_clock` gates on.
fn load_site_config(path: &Path) -> Result<(StartConfig, String), StartError> {
    let fail = |e: StartupError| StartError::new(e.exit_code(), e.to_string());
    let invalid = |key: &str, rule| {
        fail(StartupError::Config {
            path: path.to_path_buf(),
            key: key.into(),
            rule,
            at: None,
        })
    };
    let site = crate::config::load(path).map_err(fail)?;
    let secrets = crate::secrets::load(&site).map_err(fail)?;
    let Some(port) = site.http.as_ref().and_then(|h| h.port) else {
        return Err(invalid("http.port", "required"));
    };
    let standbys_needed = match site.db.sync_mode {
        SyncMode::Async | SyncMode::SingleNode => 0,
        SyncMode::Vps => 1,
        SyncMode::Any1 | SyncMode::Any2 => return Err(invalid("db.sync_mode", "reserved")),
    };
    let url = &site.db.url;
    let Some(sep) = url.find("://") else {
        return Err(invalid("db.url", "format"));
    };
    let (scheme, rest) = url.split_at(sep + 3);
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (user, host) = match rest[..auth_end].rfind('@') {
        Some(at) => (&rest[..at], &rest[at + 1..]),
        None => ("toolaah_app", rest),
    };
    let user = user.split(':').next().unwrap_or(user);
    let user = if user.is_empty() { "toolaah_app" } else { user };
    let with = |user: &str, pw: &str| format!("{scheme}{user}:{}@{host}", pct_encode(pw));
    let config = StartConfig {
        db_url: with(user, secrets.password.expose()),
        mon_url: with("toolaah_mon", secrets.mon_password.expose()),
        listen: SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)),
        standbys_needed,
        sync_mode: site.db.sync_mode,
        sync_standbys: site.db.sync_standbys,
        ai_adapter_url: site.ai_adapter.map(|a| a.url),
    };
    Ok((config, site.site))
}

/// SIGTERM (unix) or Ctrl-C.
async fn os_signal() {
    let ctrl_c = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    {
        let term = async {
            match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
                Ok(mut s) => {
                    s.recv().await;
                }
                Err(_) => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            () = ctrl_c => {}
            () = term => {}
        }
    }
    #[cfg(not(unix))]
    ctrl_c.await;
}

/// Steps 3-10: connect, fence, `Deps`, wire, build, L0, workers, bind.
pub async fn start(st: Startup) -> Result<App, StartError> {
    let wait = st.clock.clone();
    start_with(st, None, false, wait).await
}

/// [`start`] (CR-120); when `site == "test"` step 10 also mounts `wire::test_clock::routes` over
/// `clock` at `wire::test_clock::PATH`, outside every `edge::wrap`. Any other site mounts nothing.
#[cfg(feature = "test-clock")]
pub async fn start_test_clock(
    st: Startup,
    site: &str,
    clock: FakeClock,
) -> Result<App, StartError> {
    let extra = (site == "test").then(|| {
        (
            crate::wire::test_clock::PATH,
            crate::wire::test_clock::routes(clock),
        )
    });
    let wait = st.clock.clone();
    start_with(st, extra, false, wait).await
}

/// The test-stack boot (CR-129, D-609). With any `site` other than `"test"` this is
/// [`start_test_clock`] in `st.mode`, so a `Mode::Prod` startup exits 4 on an unset slot. With
/// `site == "test"` it runs in [`Mode::Test`] and mounts `POST /v1/test/clock` as
/// [`start_test_clock`] does. Without `st.deps` it builds them with `test_mode::stack_deps` (the
/// real ledger, or the marked `TestStackLedger` while `deps_prod::prod_ledger` fails). After
/// `build` it fills every still-unset slot of `test_mode::PLACEHOLDER_PORTS` with a placeholder
/// that answers 503 `3004` `port <name> not wired in the test stack` (an unset slot outside that
/// list exits 4), gives the api the `wa_outbox` placeholder while it has no `PgDb`-backed one, and
/// prints one WARN line per filled name, then for `wa_outbox` when it gets the placeholder and for
/// `bridge_auth` when no token file loads (`/wa/*` and `/asks/*` answer 401).
#[cfg(feature = "test-clock")]
pub async fn start_test_stack(
    st: Startup,
    site: &str,
    clock: FakeClock,
) -> Result<App, StartError> {
    let wait = st.clock.clone();
    start_test_stack_on(st, site, clock, wait).await
}

/// [`start_test_stack`] with the `wa_outbox` long-poll waiting on `wait` when `site == "test"`
/// (CR-163): the binary passes `main`'s `sys`, so the bridge's long-poll ends on real time while
/// everything else runs on `st.clock`: the `FakeClock`, or `sys` with [`REAL_CLOCK_ENV`] `=1`
/// (CR-183), while `clock` stays the route's. Any other `site` is [`start_test_clock`].
#[cfg(feature = "test-clock")]
async fn start_test_stack_on(
    st: Startup,
    site: &str,
    clock: FakeClock,
    wait: Arc<dyn Clock>,
) -> Result<App, StartError> {
    if site != "test" {
        return start_test_clock(st, site, clock).await;
    }
    let st = Startup {
        mode: Mode::Test,
        ..st
    };
    let extra = (
        crate::wire::test_clock::PATH,
        crate::wire::test_clock::routes(clock),
    );
    start_with(st, Some(extra), true, wait).await
}

/// Steps 3-10; `extra` is a `(path, router)` mounted on the step-10 router after the source-auth
/// injection, so no `edge::wrap` or source-auth layer covers it. `stack` is the test-stack boot of
/// [`start_test_stack`]; every other caller passes `false`. `wait` is the clock the `wa_outbox`
/// long-poll waits on (CR-163): `sys` for the binary's test stack, else `st.clock`.
async fn start_with(
    st: Startup,
    extra: Option<(&'static str, axum::Router)>,
    stack: bool,
    wait: Arc<dyn Clock>,
) -> Result<App, StartError> {
    let Startup {
        mode,
        clock,
        config,
        connector,
        deps,
        wire_extra,
    } = st;
    let conn = connect_db(&*connector, &config, &*clock).await?;
    let probe = conn
        .mon
        .fence_probe()
        .await
        .map_err(|e| StartError::new(5, format!("unclean-restart probe: {e}")))?;
    let units = load_units(conn.pg.as_ref()).await?;
    let dp = match (deps, &conn.pg) {
        (Some(dp), _) => dp,
        (None, Some(pg)) => built_deps(pg, clock.clone(), stack).await?,
        (None, None) => {
            return Err(StartError::new(
                4,
                "Deps: no PgDb handle to build settings (M04), outbox (M21) and ledger (M02) from",
            ));
        }
    };
    let deps = Deps {
        db: conn.db.clone(),
        clock: clock.clone(),
        settings: dp.settings,
        outbox: dp.outbox,
        ledger: dp.ledger,
        pg: conn.pg.clone(),
        units,
    };
    let mut b = StateBuilder::new(clock, conn.db, conn.mon);
    if let Some(pg) = conn.pg {
        b.set_pg(pg);
    }
    if let Some(url) = &config.ai_adapter_url {
        b.set_ai_adapter_url(url.clone());
    }
    b.set_sync(config.sync_mode, config.sync_standbys.clone());
    wire_all(&mut b, &deps);
    if let Some(extra) = wire_extra {
        extra(&mut b, &deps);
    }
    let mut state = b.build(mode)?;
    let wa_outbox = stack_placeholders(&mut state, stack)?;
    state.ready.set_db_ok(true);
    state.ready.set_standbys_needed(config.standbys_needed);
    state.ready.set_fenced(fenced(&probe));
    let l0 = state
        .mon
        .current_wal_lsn()
        .await
        .map_err(|e| StartError::new(5, format!("startup ack L0: {e}")))?;
    state.set_startup_l0(l0);
    let mut router = router_with(
        &state,
        wa_outbox,
        Path::new(crate::bridge::BRIDGE_TOKEN_PATH),
        wait,
    )?;
    if let Some((path, extra)) = extra {
        router = router.route_service(path, extra.into_service::<axum::body::Body>());
    }
    spawn_all(&state);

    let listener = TcpListener::bind(config.listen)
        .await
        .map_err(|e| StartError::new(1, format!("bind {}: {e}", config.listen)))?;
    let addr = listener
        .local_addr()
        .map_err(|e| StartError::new(1, format!("bind {}: {e}", config.listen)))?;
    let stop = state.shutdown();
    let done = tokio::spawn(async move {
        let serve = axum::serve(listener, router).with_graceful_shutdown(async move {
            stop.wait().await;
        });
        if let Err(e) = serve.await {
            eprintln!("toolaah-core-bin: http: {e}");
        }
    });
    Ok(App {
        state,
        addr,
        http: Http::new(done),
    })
}

/// Step 10's router, the one [`start`] serves: the api router over [`api_state`], the
/// pending-delivery report, the invoice paths, the notes paths, `GET /v1/vaults` (CR-164; 503
/// `3004` without a `PgDb`), the requeue path and the contacts / send-switch paths (CR-201;
/// `NoBridge` always, 503 `3004` with the slot unset), each mount in its own
/// `edge::wrap`, then the source-auth injection when the api has a `bridge_auth`, which comes from
/// `/run/secrets/core_bridge_token` (`bridge::BRIDGE_TOKEN_PATH`; unset, so 401, when that file is
/// missing or empty). Exit 4 when the api state cannot be built.
pub fn router(state: &AppState) -> Result<axum::Router, StartError> {
    router_with_bridge_token(state, Path::new(crate::bridge::BRIDGE_TOKEN_PATH))
}

/// [`router`] with the bridge token read from `token_path` instead of the fixed path (CR-144),
/// so tests can show the wiring without a file at `/run/secrets`. The `wa_outbox` long-poll waits
/// on `state.clock`.
pub fn router_with_bridge_token(
    state: &AppState,
    token_path: &Path,
) -> Result<axum::Router, StartError> {
    router_with(state, None, token_path, state.clock.clone())
}

/// [`router`], with `wa_outbox` given to the api state when it has none (the test stack only), the
/// bridge token read from `token_path` and the `wa_outbox` long-poll waiting on `wait`.
fn router_with(
    state: &AppState,
    wa_outbox: Option<Arc<dyn WaOutboxSource>>,
    token_path: &Path,
    wait: Arc<dyn Clock>,
) -> Result<axum::Router, StartError> {
    let api = api_state(state, wa_outbox, token_path, wait)?;
    let reports = toolaah_api::edge::wrap(
        crate::wire::pending_delivery::routes(state.pending_delivery.clone()),
        state.clock.clone(),
    );
    let bridge = api.bridge_auth.clone();
    let invoices = toolaah_api::edge::wrap(
        crate::wire::invoice::routes(state.invoice.clone(), bridge.clone()),
        state.clock.clone(),
    );
    // `route_service` refuses a `Router`, so the wrapped one goes in as a plain service.
    let mut router = toolaah_api::router::router(api).route_service(
        crate::wire::pending_delivery::PATH,
        reports.into_service::<axum::body::Body>(),
    );
    for path in crate::wire::invoice::PATHS {
        router = router.route_service(path, invoices.clone().into_service::<axum::body::Body>());
    }
    let notes_auth = bridge
        .clone()
        .unwrap_or_else(|| Arc::new(NoBridge) as Arc<dyn BridgeAuth>);
    let notes = toolaah_api::edge::wrap(
        crate::wire::notes::router(notes_auth).with_state(state.clone()),
        state.clock.clone(),
    );
    for path in crate::wire::notes::PATHS {
        router = router.route_service(path, notes.clone().into_service::<axum::body::Body>());
    }
    let vaults = toolaah_api::edge::wrap(
        crate::wire::vaults::router().with_state(state.clone()),
        state.clock.clone(),
    );
    for path in crate::wire::vaults::PATHS {
        router = router.route_service(path, vaults.clone().into_service::<axum::body::Body>());
    }
    let requeue_auth = bridge
        .clone()
        .unwrap_or_else(|| Arc::new(NoBridge) as Arc<dyn BridgeAuth>);
    let requeue = toolaah_api::edge::wrap(
        crate::wire::admin::requeue_router(requeue_auth, crate::wire::admin::requeue_store(state)),
        state.clock.clone(),
    );
    for path in crate::wire::admin::PATHS {
        router = router.route_service(path, requeue.clone().into_service::<axum::body::Body>());
    }
    // CR-201: always the deny-all bridge auth, even with a loaded token file.
    let contacts = toolaah_api::edge::wrap(
        crate::wire::contacts::routes(state.contacts.clone(), Arc::new(NoBridge)),
        state.clock.clone(),
    );
    for path in crate::wire::contacts::PATHS {
        router = router.route_service(path, contacts.clone().into_service::<axum::body::Body>());
    }
    // CR-177: no `edge::wrap` here; its 512 KB body cap would refuse files up to 10 MB.
    let media_auth = bridge
        .clone()
        .unwrap_or_else(|| Arc::new(NoBridge) as Arc<dyn BridgeAuth>);
    let media = crate::wire::wa_media::router(media_auth, state.clone());
    for path in crate::wire::wa_media::PATHS {
        router = router.route_service(path, media.clone().into_service::<axum::body::Body>());
    }
    if let Some(auth) = bridge {
        router = toolaah_api::edge::with_source_auth(router, Arc::new(BridgeSource(auth)));
    }
    Ok(router)
}

/// Step 6 without injected `DepPorts`: `test_mode::stack_deps` for the test stack, else
/// `deps_prod::prod_deps`.
#[cfg(feature = "test-clock")]
async fn built_deps(
    pg: &Arc<PgDb>,
    clock: Arc<dyn Clock>,
    stack: bool,
) -> Result<DepPorts, StartError> {
    if stack {
        crate::test_mode::stack_deps(pg, clock).await
    } else {
        crate::deps_prod::prod_deps(pg, clock).await
    }
}

/// Without `test-clock` there is no test stack: always `deps_prod::prod_deps`.
#[cfg(not(feature = "test-clock"))]
async fn built_deps(
    pg: &Arc<PgDb>,
    clock: Arc<dyn Clock>,
    _stack: bool,
) -> Result<DepPorts, StartError> {
    crate::deps_prod::prod_deps(pg, clock).await
}

/// The test-stack step after `build` (CR-129): `test_mode::fill_placeholders` on a clone of the
/// slots, stored back before the router and workers see them, with one WARN line per filled name
/// in `PORTS` order. The `wa_outbox` placeholder for the api; `None` when not `stack`. The
/// `wa_outbox` and `bridge_auth` WARN lines come from `api_state` (CR-144).
#[cfg(feature = "test-clock")]
fn stack_placeholders(
    state: &mut AppState,
    stack: bool,
) -> Result<Option<Arc<dyn WaOutboxSource>>, StartError> {
    if !stack {
        return Ok(None);
    }
    let mut ports = (*state.ports).clone();
    let filled = crate::test_mode::fill_placeholders(&mut ports)?;
    state.ports = Arc::new(ports);
    for name in filled {
        eprintln!(
            "toolaah-core-bin: WARN port {name} not wired in the test stack; placeholder answers 503"
        );
    }
    Ok(Some(Arc::new(crate::test_mode::Unwired)))
}

/// Without `test-clock` there is no test stack and nothing to fill.
#[cfg(not(feature = "test-clock"))]
fn stack_placeholders(
    _state: &mut AppState,
    _stack: bool,
) -> Result<Option<Arc<dyn WaOutboxSource>>, StartError> {
    Ok(None)
}

/// The M06 `Units` snapshot for `Deps.units`: one `PgUnits::load` on the reads pool of `pg`
/// (CR-085); `None` without a handle. A failed load exits 5.
#[cfg(feature = "postgres")]
async fn load_units(pg: Option<&Arc<PgDb>>) -> Result<Option<Arc<CommodityUnits>>, StartError> {
    let Some(pg) = pg else {
        return Ok(None);
    };
    let units = PgUnits::new(pg.reads().clone());
    units
        .load()
        .await
        .map_err(|e| StartError::new(5, format!("units snapshot: {e}")))?;
    Ok(units.snapshot())
}

/// Without the `postgres` feature there is no loader, so `Deps.units` stays `None`.
#[cfg(not(feature = "postgres"))]
async fn load_units(_: Option<&Arc<PgDb>>) -> Result<Option<Arc<CommodityUnits>>, StartError> {
    Ok(None)
}

/// Step 4: retries until connected; exit 5 once [`DB_DOWN_LIMIT`] has passed on `clock`.
async fn connect_db(
    connector: &dyn Connector,
    config: &StartConfig,
    clock: &dyn Clock,
) -> Result<Connected, StartError> {
    let start = clock.monotonic();
    let limit = start.checked_add(DB_DOWN_LIMIT).unwrap_or(start);
    let down = |e: &dyn std::fmt::Display| {
        StartError::new(
            5,
            format!("database down for {} s: {e}", DB_DOWN_LIMIT.as_secs()),
        )
    };
    loop {
        let attempt = tokio::select! {
            r = connector.connect(config) => r,
            () = clock.sleep_until(limit) => return Err(down(&"connect timed out")),
        };
        match attempt {
            Ok(conn) => return Ok(conn),
            Err(e) => {
                let now = clock.monotonic();
                if now >= limit {
                    return Err(down(&e));
                }
                eprintln!("toolaah-core-bin: database not reachable, retrying: {e}");
                let next = now.checked_add(DB_RETRY).unwrap_or(limit).min(limit);
                clock.sleep_until(next).await;
            }
        }
    }
}

/// Stand-ins for registry files that do not export `wire` / `spawn` yet (U0.9 seeds). A file's
/// own `pub fn` shadows these through the inner glob import in [`wire_all`] / [`spawn_all`].
/// CR-046: allow(dead_code) — once every worker (U2.02) or wire file exports its fn, the
/// seed is unused until a new registry file lands without one. Do not remove the seeds.
#[allow(dead_code)]
mod seed {
    use tokio::task::JoinHandle;

    use crate::state::{AppState, Deps, Shutdown, StateBuilder};

    pub fn wire(_: &mut StateBuilder, _: &Deps) {}

    pub fn spawn(_: &AppState, _: Shutdown) -> JoinHandle<()> {
        tokio::spawn(async {})
    }
}

/// Step 7: every `wire/<res>.rs` `wire(b, d)`, in registry order.
pub fn wire_all(b: &mut StateBuilder, d: &Deps) {
    macro_rules! wire_one {
        ($m:ident) => {{
            #[allow(unused_imports)]
            use seed::wire;
            {
                #[allow(unused_imports)]
                use crate::wire::$m::*;
                wire(b, d);
            }
        }};
    }
    crate::wire::for_each_wire!(wire_one);
}

/// Step 9: every `workers/<name>.rs` `spawn(s, shutdown)`, in registry order.
pub fn spawn_all(s: &AppState) -> Vec<JoinHandle<()>> {
    let mut handles = Vec::new();
    macro_rules! spawn_one {
        ($m:ident) => {{
            #[allow(unused_imports)]
            use seed::spawn;
            {
                #[allow(unused_imports)]
                use crate::workers::$m::*;
                handles.push(spawn(s, s.shutdown()));
            }
        }};
    }
    crate::workers::for_each_worker!(spawn_one);
    handles
}

/// Step 10 input: the api state with the readiness `Db` wrapper and every port slot that is set;
/// `trade_service`, `wa_flow` and the `outbox_from` `wa_outbox` go in the CR-179 stamp decorators
/// ([`StampTrades`], [`StampWaFlow`], [`StampOutboxSource`]).
/// The api-local seams `trade_reader` and `trade_events` (CR-115) pass from their non-`PORTS`
/// slots when set. CR-144: `bridge_auth` is `bridge::BridgeToken::load(token_path)`, in prod
/// `/run/secrets/core_bridge_token`, and stays unset (`/wa/*` and `/asks/*` answer 401) when that
/// file is missing or empty. `wa_outbox` is `bridge::outbox_from` when the state has a `PgDb`
/// handle (a refused kind set exits 4), its queue on `s.clock` and its long-poll wait on `wait`
/// (CR-163). `WaFlow` stays unset, so a correct bearer on `/wa/*` gets
/// 503 `3004` (evidence/U2.00z/remaining.md). The test stack passes its `wa_outbox` placeholder
/// (CR-129), used only while `wa_outbox` is still unset, and gets one WARN line when the
/// placeholder is given and one when `bridge_auth` stays unset.
fn api_state(
    s: &AppState,
    wa_outbox: Option<Arc<dyn WaOutboxSource>>,
    token_path: &Path,
    wait: Arc<dyn Clock>,
) -> Result<toolaah_api::edge::AppState, StartError> {
    let (Some(read), Some(settings)) = (s.ports.read.clone(), s.ports.settings.clone()) else {
        return Err(StartError::new(
            4,
            "the api router needs the Read and Settings port slots",
        ));
    };
    let mut api = toolaah_api::edge::AppState::new(
        read,
        settings,
        Arc::new(ReadyDb { state: s.clone() }),
        s.clock.clone(),
    );
    macro_rules! pass {
        ($($slot:ident, $with:ident;)*) => {
            $(if let Some(port) = s.ports.$slot.clone() {
                api = api.$with(port);
            })*
        };
    }
    pass! {
        party_service, with_party_service;
        alias_matcher, with_alias_matcher;
        pricing, with_pricing;
        tax, with_tax;
        stock_service, with_stock_service;
        alloc_service, with_alloc_service;
        alloc_engine, with_alloc_engine;
        excess_ledger, with_excess_ledger;
        do_service, with_do_service;
        doc_store, with_doc_store;
        series, with_series;
        render, with_render;
        vault_delivery, with_vault_delivery;
        template_store, with_template_store;
        delivery_service, with_delivery_service;
        recon, with_recon;
        asks, with_asks;
        sheet, with_sheet;
    }
    if let Some(trades) = s.ports.trade_service.clone() {
        api = api.with_trade_service(Arc::new(StampTrades::new(
            trades,
            s.clock.clone(),
            STAMPS.clone(),
            s.ports.metrics.clone(),
        )));
    }
    if let Some(flow) = s.ports.wa_flow.clone() {
        api = api.with_wa_flow(Arc::new(StampWaFlow::new(
            flow,
            s.clock.clone(),
            STAMPS.clone(),
        )));
    }
    if let Some(reader) = s.trade_reader.clone() {
        api = api.with_trade_reader(reader);
    }
    if let Some(events) = s.trade_events.clone() {
        api = api.with_trade_events(events);
    }
    if let Some(token) = crate::bridge::BridgeToken::load(token_path) {
        api = api.with_bridge_auth(Arc::new(token));
    }
    // Without the `postgres` feature there is no outbox source to wait.
    #[cfg(not(feature = "postgres"))]
    let _ = wait;
    #[cfg(feature = "postgres")]
    if let Some(pg) = &s.pg {
        let outbox = crate::bridge::outbox_from(pg, s.clock.clone(), wait)
            .map_err(|e| StartError::new(4, format!("wa_outbox: {e}")))?;
        api = api.with_wa_outbox(Arc::new(StampOutboxSource::new(
            Arc::new(outbox),
            s.clock.clone(),
            STAMPS.clone(),
            s.ports.metrics.clone(),
        )));
    }
    let stack = wa_outbox.is_some();
    if let Some(outbox) = wa_outbox
        && api.wa_outbox.is_none()
    {
        api = api.with_wa_outbox(outbox);
        eprintln!(
            "toolaah-core-bin: WARN port wa_outbox not wired in the test stack; placeholder \
             answers 503"
        );
    }
    if stack && api.bridge_auth.is_none() {
        eprintln!(
            "toolaah-core-bin: WARN port bridge_auth not wired in the test stack; left unset, /wa/* \
             and /asks/* answer 401"
        );
    }
    Ok(api)
}

/// Writes `row` through `metrics` in a detached task, so the caller never waits on it (CR-179). No
/// slot: nothing, and no log line. An `Err`: one stderr line with the path and the error code only.
pub fn write_latency(metrics: Option<Arc<dyn Metrics>>, row: LatencyRow) {
    let Some(metrics) = metrics else {
        return;
    };
    tokio::spawn(async move {
        let path = row.path.clone();
        if let Err(e) = metrics.latency(row).await {
            eprintln!(
                "toolaah-core-bin: metrics: {path} row not written: {}",
                e.code.as_str()
            );
        }
    });
}

/// `m` as µs; `None` when absent or past the i64 range.
fn micros(m: Option<Mono>) -> Option<i64> {
    m.and_then(mono_micros)
}

/// Sets to `None` each point lower than the last point kept before it (the order rule).
pub fn non_decreasing(points: &mut [Option<i64>]) {
    let mut last: Option<i64> = None;
    for p in points.iter_mut() {
        if let Some(v) = *p {
            if last.is_some_and(|l| v < l) {
                *p = None;
            } else {
                last = Some(v);
            }
        }
    }
}

/// The WA row for `reply` to `msg`, acked with bridge stamps `t0`, `t1`, `t7`.
fn wa_row(reply: ReplyStamps, msg: MsgStamps, [t0, t1, t7]: [UtcTime; 3]) -> LatencyRow {
    let mut core = [
        micros(msg.t2),
        micros(msg.t3),
        micros(msg.t4.or(msg.t3)),
        mono_micros(reply.t5),
        micros(reply.t6),
    ];
    non_decreasing(&mut core);
    let mut row = LatencyRow::default();
    row.path = if msg.file {
        "file"
    } else if msg.t4.is_some() {
        "cloud"
    } else {
        "code"
    }
    .to_owned();
    row.t0 = utc_micros(t0);
    row.t1 = utc_micros(t1);
    [row.t2, row.t3, row.t4, row.t5, row.t6] = core;
    row.t7 = utc_micros(t7);
    row.outcome = "ok".to_owned();
    row
}

/// The `WaFlow` decorator that stamps t2 and t3 (module doc, CR-179).
pub struct StampWaFlow {
    inner: Arc<dyn WaFlow>,
    clock: Arc<dyn Clock>,
    book: Arc<StampBook>,
}

impl StampWaFlow {
    /// Wraps `inner`, stamping on `clock` into `book`.
    pub fn new(inner: Arc<dyn WaFlow>, clock: Arc<dyn Clock>, book: Arc<StampBook>) -> StampWaFlow {
        StampWaFlow { inner, clock, book }
    }
}

impl WaFlow for StampWaFlow {
    // Hand-written `async_trait` shape: `async-trait` is only a dev-dependency here.
    fn inbound<'life0, 'async_trait>(
        &'life0 self,
        msg: WaInbound,
        elapsed_ms: u32,
        budget_ms: u32,
    ) -> BoxFut<'async_trait, InboundAck>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let t2 = self.clock.monotonic();
            let (msg_id, file) = (msg.msg_id.clone(), msg.media_ref.is_some());
            let res = self.inner.inbound(msg, elapsed_ms, budget_ms).await;
            if let Ok(InboundAck::Accepted { .. }) = &res {
                self.book
                    .wa_parsed(&msg_id, t2, self.clock.monotonic(), file);
            }
            res
        })
    }
}

/// The `WaOutboxSource` decorator that stamps t6 and writes the WA row at the ack (module doc,
/// CR-179).
pub struct StampOutboxSource {
    inner: Arc<dyn WaOutboxSource>,
    clock: Arc<dyn Clock>,
    book: Arc<StampBook>,
    metrics: Option<Arc<dyn Metrics>>,
}

impl StampOutboxSource {
    /// Wraps `inner`, stamping on `clock` into `book` and writing rows through `metrics`.
    pub fn new(
        inner: Arc<dyn WaOutboxSource>,
        clock: Arc<dyn Clock>,
        book: Arc<StampBook>,
        metrics: Option<Arc<dyn Metrics>>,
    ) -> StampOutboxSource {
        StampOutboxSource {
            inner,
            clock,
            book,
            metrics,
        }
    }
}

impl WaOutboxSource for StampOutboxSource {
    fn outbox(&self, cursor: Option<String>, wait_ms: u32) -> BoxFut<'_, WaOutboxPage> {
        Box::pin(async move {
            let page = self.inner.outbox(cursor, wait_ms).await?;
            let t6 = self.clock.monotonic();
            for item in &page.items {
                self.book.handed_out(item.id, t6);
            }
            Ok(page)
        })
    }

    fn ack(&self, id: OutboxId, ack: WaAck) -> BoxFut<'_, ()> {
        Box::pin(async move {
            let bridge = [ack.t0, ack.t1, ack.t7];
            self.inner.ack(id, ack).await?;
            if let Some((reply, msg)) = self.book.take_reply(id, self.clock.monotonic()) {
                write_latency(self.metrics.clone(), wa_row(reply, msg, bridge));
            }
            Ok(())
        })
    }
}

/// The `TradeService` decorator that writes the `ui_save` row for `create` and `edit` (module
/// doc, CR-179) and wakes the `reallot` worker after a committed save (CR-185).
pub struct StampTrades {
    inner: Arc<dyn TradeService>,
    clock: Arc<dyn Clock>,
    book: Arc<StampBook>,
    metrics: Option<Arc<dyn Metrics>>,
    wake: Arc<Notify>,
}

impl StampTrades {
    /// Wraps `inner`, stamping on `clock` into `book` and writing rows through `metrics`; a save
    /// wakes the process-wide `workers::reallot::REALLOT_WAKE`.
    pub fn new(
        inner: Arc<dyn TradeService>,
        clock: Arc<dyn Clock>,
        book: Arc<StampBook>,
        metrics: Option<Arc<dyn Metrics>>,
    ) -> StampTrades {
        StampTrades {
            inner,
            clock,
            book,
            metrics,
            wake: Arc::clone(&REALLOT_WAKE),
        }
    }

    /// This decorator waking `wake` instead of `REALLOT_WAKE`; a test seam (CR-185).
    pub fn with_wake(mut self, wake: Arc<Notify>) -> StampTrades {
        self.wake = wake;
        self
    }

    /// Stamps t5 for a save that started at `t2`, records its commit and writes its row.
    fn saved(&self, t2: Mono, res: &Result<Trade, Error>) {
        let t5 = self.clock.monotonic();
        if let Ok(trade) = res {
            self.book.saved(trade.id, trade.version, t5);
        }
        let mut row = LatencyRow::default();
        row.path = "ui_save".to_owned();
        row.t2 = mono_micros(t2);
        row.t5 = mono_micros(t5);
        row.t6 = row.t5;
        row.t_commit = row.t5;
        row.outcome = if res.is_ok() { "ok" } else { "error" }.to_owned();
        write_latency(self.metrics.clone(), row);
        self.committed(res);
    }

    /// Wakes the `reallot` worker after an `Ok` save, whose inner call has committed (CR-185).
    fn committed(&self, res: &Result<Trade, Error>) {
        if res.is_ok() {
            self.wake.notify_one();
        }
    }
}

// Hand-written `async_trait` shapes: `async-trait` is only a dev-dependency here.
impl TradeService for StampTrades {
    fn create<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        body: TradeCreate,
    ) -> BoxFut<'async_trait, Trade>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let t2 = self.clock.monotonic();
            let res = self.inner.create(ctx, body).await;
            self.saved(t2, &res);
            res
        })
    }

    fn edit<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: TradeId,
        expected: Version,
        patch: TradePatch,
    ) -> BoxFut<'async_trait, Trade>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let t2 = self.clock.monotonic();
            let res = self.inner.edit(ctx, id, expected, patch).await;
            self.saved(t2, &res);
            res
        })
    }

    fn fix<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: TradeId,
        expected: Version,
        mcx_paise: Money,
    ) -> BoxFut<'async_trait, Trade>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        self.inner.fix(ctx, id, expected, mcx_paise)
    }

    fn cancel<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: TradeId,
        expected: Version,
    ) -> BoxFut<'async_trait, Trade>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        self.inner.cancel(ctx, id, expected)
    }

    fn total<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: TradeId,
        expected: Version,
        peti: u32,
    ) -> BoxFut<'async_trait, Trade>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let res = self.inner.total(ctx, id, expected, peti).await;
            self.committed(&res);
            res
        })
    }

    fn more<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: TradeId,
        peti: u32,
    ) -> BoxFut<'async_trait, Trade>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let res = self.inner.more(ctx, id, peti).await;
            self.committed(&res);
            res
        })
    }

    fn side_fix<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: TradeId,
        expected: Version,
        side: Side,
    ) -> BoxFut<'async_trait, Trade>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            let res = self.inner.side_fix(ctx, id, expected, side).await;
            self.committed(&res);
            res
        })
    }
}

/// The edge `SourceAuth` over the api's `BridgeAuth`: the same bridge token as `/wa/*`.
struct BridgeSource(Arc<dyn BridgeAuth>);

impl SourceAuth for BridgeSource {
    fn verify(&self, token: &str) -> bool {
        self.0.verify(token)
    }
}

/// The notes, requeue and media mounts' `BridgeAuth` while the api has none, and the contacts
/// mount's always (CR-201): every bearer is wrong (D-602c).
struct NoBridge;

impl BridgeAuth for NoBridge {
    fn verify(&self, _token: &str) -> bool {
        false
    }
}

/// `Db` for the api: `quorum_probe` is the readiness rule; `tx` is the real Db's.
struct ReadyDb {
    state: AppState,
}

// Written out as the `async_trait` expansion: `async-trait` is only a dev-dependency here.
impl Db for ReadyDb {
    fn tx<'life0, 'async_trait>(&'life0 self) -> BoxFut<'async_trait, Box<dyn Tx>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        self.state.db.tx()
    }

    fn quorum_probe<'life0, 'async_trait>(&'life0 self) -> BoxFut<'async_trait, ()>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        let ready = self.state.is_ready();
        Box::pin(async move {
            if ready {
                Ok(())
            } else {
                Err(Error::new(ErrorCode::QuorumLost, "not ready"))
            }
        })
    }
}

/// Shutdown in order; returns the exit code (always 0).
pub async fn graceful_stop(state: &AppState, http: Http) -> u8 {
    // 1. Stop accepting: the server's graceful signal and the workers' signal.
    state.trigger_shutdown();
    let clock = &*state.clock;
    let now = clock.monotonic();
    let drain_until = now.checked_add(DRAIN).unwrap_or(now);
    // 2. Cancel AI/parse tasks; collect their claims.
    let pairs = state.cancel_tasks(drain_until).await;
    // 3. Drain HTTP.
    http.drain(clock, drain_until).await;
    // 4. Await detached COMMITs.
    let now = clock.monotonic();
    if !state
        .await_commits(now.checked_add(COMMIT_WAIT).unwrap_or(now))
        .await
    {
        eprintln!(
            "toolaah-core-bin: COMMIT wait cut at {} s",
            COMMIT_WAIT.as_secs()
        );
    }
    // 5. Release the claims this process held.
    if let Some(idem) = &state.ports.idem
        && let Err(e) = idem.release_own(&pairs).await
    {
        eprintln!("toolaah-core-bin: release_own: {e}");
    }
    0
}

/// M01 pools through `toolaah-db` plus the dedicated `toolaah_mon` connection (step 4).
pub struct PgConnector {
    clock: Arc<dyn Clock>,
}

impl PgConnector {
    /// A connector whose pools time out on `clock`.
    pub fn new(clock: Arc<dyn Clock>) -> PgConnector {
        PgConnector { clock }
    }
}

fn db_err(e: impl std::fmt::Display) -> Error {
    Error::new(ErrorCode::Internal, e.to_string())
}

/// `e` with every password of `cfg`'s two URLs, as written and decoded, replaced by `***`.
fn scrub(mut e: Error, cfg: &StartConfig) -> Error {
    let mut detail = e.detail.into_owned();
    for url in [&cfg.db_url, &cfg.mon_url] {
        if let Some((_, pw)) = url_password(url) {
            for s in [pw.to_string(), pct_decode(pw)] {
                if !s.is_empty() {
                    detail = detail.replace(&s, "***");
                }
            }
        }
    }
    e.detail = detail.into();
    e
}

impl Connector for PgConnector {
    fn connect<'a>(&'a self, cfg: &'a StartConfig) -> BoxFut<'a, Connected> {
        Box::pin(async move {
            let attempt = async {
                let db_cfg = DbConfig {
                    standbys_needed: cfg.standbys_needed,
                    ..DbConfig::new(cfg.db_url.clone())
                };
                let db = PgDb::new(db_cfg, self.clock.clone())?;
                sqlx::query("SELECT 1")
                    .execute(db.reads())
                    .await
                    .map_err(db_err)?;
                let mon = PgConnection::connect(&cfg.mon_url).await.map_err(db_err)?;
                let db = Arc::new(db);
                Ok(Connected {
                    db: db.clone(),
                    pg: Some(db),
                    mon: Arc::new(PgMon::new(mon)),
                })
            };
            attempt.await.map_err(|e| scrub(e, cfg))
        })
    }
}

/// The dedicated non-pool `toolaah_mon` connection.
pub struct PgMon {
    conn: Mutex<PgConnection>,
}

impl PgMon {
    /// Wraps an open connection.
    pub fn new(conn: PgConnection) -> PgMon {
        PgMon {
            conn: Mutex::new(conn),
        }
    }
}

fn lsn(v: i64) -> u64 {
    u64::try_from(v).unwrap_or(0)
}

impl Mon for PgMon {
    fn fence_probe(&self) -> BoxFut<'_, FenceProbe> {
        Box::pin(async move {
            let mut c = self.conn.lock().await;
            let (read_only, wal_end, flush): (bool, i64, Option<i64>) = sqlx::query_as(
                "SELECT current_setting('default_transaction_read_only') = 'on', \
                 (pg_current_wal_lsn() - '0/0'::pg_lsn)::bigint, \
                 (SELECT max(flush_lsn - '0/0'::pg_lsn) FROM pg_stat_replication)::bigint",
            )
            .fetch_one(&mut *c)
            .await
            .map_err(db_err)?;
            Ok(FenceProbe {
                read_only,
                wal_end: lsn(wal_end),
                standby_flush: flush.map(lsn),
            })
        })
    }

    fn current_wal_lsn(&self) -> BoxFut<'_, u64> {
        Box::pin(async move {
            let mut c = self.conn.lock().await;
            let (l0,): (i64,) =
                sqlx::query_as("SELECT (pg_current_wal_lsn() - '0/0'::pg_lsn)::bigint")
                    .fetch_one(&mut *c)
                    .await
                    .map_err(db_err)?;
            Ok(lsn(l0))
        })
    }

    fn standbys(&self) -> BoxFut<'_, Vec<Standby>> {
        Box::pin(async move {
            let mut c = self.conn.lock().await;
            let rows: Vec<(String, bool, i64, Option<i64>)> = sqlx::query_as(
                "SELECT application_name, state = 'streaming', \
                 coalesce((flush_lsn - '0/0'::pg_lsn)::bigint, 0), \
                 (extract(epoch FROM flush_lag) * 1000)::bigint \
                 FROM pg_stat_replication",
            )
            .fetch_all(&mut *c)
            .await
            .map_err(db_err)?;
            Ok(rows
                .into_iter()
                .map(|(name, streaming, flush, lag)| Standby {
                    name,
                    streaming,
                    flush_lsn: lsn(flush),
                    flush_lag_ms: lag.map(lsn),
                })
                .collect())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Token;

    impl BridgeAuth for Token {
        fn verify(&self, token: &str) -> bool {
            token == "bridge-secret"
        }
    }

    #[test]
    fn source_trust_bridge_source_checks_the_bridge_token() {
        let source = BridgeSource(Arc::new(Token));
        assert!(source.verify("bridge-secret"));
        assert!(!source.verify("bridge-secreT"));
        assert!(!source.verify(""));
    }
}

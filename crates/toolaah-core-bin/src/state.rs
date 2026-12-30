#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! M37 `AppState`, `StateBuilder` and `Deps` (04-lld/02-w2-core-bin §0-1; 04-lld/02-shared-files §1;
//! 04-lld/02-w2-wiring §1).
//!
//! - **Port slots.** One `Option<Arc<dyn Port>>` slot and one `set_<port>` setter per trait in
//!   `toolaah_ports::MODULE_PORTS`, except `Db` (held as `db`), `SiteConfig` (start-up only), the
//!   marker traits `Api`, `Prompts`, `Ui`, `Deploy`, `Ops`, `E2e`, and `WaBridge` (the Node
//!   bridge's view of core). [`PORTS`] lists the slots. Wire files (`wire/<res>.rs`) call the
//!   setters from `pub fn wire(b: &mut StateBuilder, d: &Deps)`.
//! - **Prod and test.** [`StateBuilder::build`] in [`Mode::Prod`] refuses any slot that is unset or
//!   marked mock with exit 4 and lists every such port; [`Mode::Test`] accepts both.
//! - **Readiness.** `ready()` holds only when db is ok, the last good quorum read is at most 1 s old
//!   on `Clock`, with standbys needed >= 1 the standby is streaming with flush lag <= 50 ms, the node
//!   is not fenced, no worker is unhealthy and the `ack` slot is filled. Nothing degrades
//!   "not ready" to ready.
//! - **`ack` / `sse`.** [`AckGate`] and [`SseHub`] live in set-once slots that U2.02's workers fill
//!   in `spawn`. While `ack` is empty a wait is 3001 `QUORUM_LOST`; while `sse` is empty a publish
//!   is dropped and a subscribe is 3004 `BUSY`.
//! - **Late `SettleService` (CR-165).** `wire/wa_flow.rs` (ORDER 52) needs M38, which
//!   `wire/notes.rs` (ORDER 70) builds. [`StateBuilder::late_settle_service`] hands out a
//!   `SettleService` that forwards to one shared set-once cell, and
//!   [`StateBuilder::fill_late_settle_service`] fills it with the slot's `Settle`. While the cell is
//!   empty every call is 3004 `BUSY`. No wire order changes and nothing does I/O.
//! - **CPU permits.** `cpu.solver` and `cpu.render` are `Semaphore(1)`; [`acquire`] waits at most the
//!   per-op timeout on `Clock`, then 3004 `BUSY`.
//! - **Shutdown (A27).** Cancellable AI/parse tasks run on one path and detached COMMITs on another.
//!   On cancel, each claim task returns its `(key, attempt_id)`; the shutdown path collects at most
//!   64 of them for `Idem::release_own`. No per-request field or registry exists for this.
//!
//! `AppState` is built once and is `Clone`; after `build` it is read-only apart from atomics, the
//! set-once `ack`/`sse` slots and the task sets.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in the ports crate.
#![allow(clippy::result_large_err)]

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use tokio::sync::{Semaphore, SemaphorePermit, watch};
use tokio::task::JoinSet;
use toolaah_api::routes::trades::{TradeEvents, TradeReader};
use toolaah_clock::Clock;
use toolaah_commodity::units::CommodityUnits;
use toolaah_db::db::PgDb;
use toolaah_ports::{
    AiAdapter, AliasMatcher, AllocEngine, AllocService, AskRef, Asks, Db, DeliveryService,
    DoService, DocStore, Error, ErrorCode, ExcessLedger, Idem, Ingest, Ledger, Metrics, Mono, Note,
    NoteService, Notify, Outbox, PartyService, Pricing, QtyCut, Read, Recon, Render, Series,
    Settings, SettleService, Settlement, SettlementId, Sheet, StockService, Tax, TemplateStore,
    TradeService, Units, VaultDelivery, WaFlow, WaParse, WriteCtx,
};
use toolaah_types::{AskId, TradeId, Version};

use crate::config::SyncMode;
use crate::wire::contacts::Cores as Contacts;
use crate::wire::invoice::InvoiceApi;
use crate::wire::pending_delivery::Reports;
use crate::workers::sse_hub::Subscription;

/// Boxed `Send` future returned by the object-safe traits here (`async-trait` is a dev-dep only).
pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

/// Oldest quorum read that still counts as fresh (04-lld/02-w2-core-bin §1).
pub const QUORUM_FRESH: Duration = Duration::from_secs(1);
/// Largest standby flush lag that is still ready (04-lld/02-w2-core-bin §1).
pub const MAX_FLUSH_LAG_MS: u64 = 50;
/// Cap on the `(key, attempt_id)` pairs passed to `Idem::release_own` (A27).
pub const MAX_RELEASE_PAIRS: usize = 64;

/// Library run mode: the binary is always `Prod`; tests start the app in `Test`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Every port slot must be set with a real impl.
    Prod,
    /// Slots may stay unset or mocked.
    Test,
}

/// A start-up step failed: the process exit code (2 config, 3 secrets, 4 wiring, 5 DB) and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartError {
    code: u8,
    msg: String,
}

impl StartError {
    /// A failure with exit `code`.
    pub fn new(code: u8, msg: impl Into<String>) -> StartError {
        StartError {
            code,
            msg: msg.into(),
        }
    }

    /// The process exit code.
    pub fn exit_code(&self) -> u8 {
        self.code
    }
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.msg)
    }
}

impl std::error::Error for StartError {}

/// What wire files build their impls from (04-lld/02-w2-wiring §1).
#[derive(Clone)]
pub struct Deps {
    /// M01 database.
    pub db: Arc<dyn Db>,
    /// The only time source.
    pub clock: Arc<dyn Clock>,
    /// M04 settings snapshot.
    pub settings: Arc<dyn Settings>,
    /// M21 outbox.
    pub outbox: Arc<dyn Outbox>,
    /// M02 ledger.
    pub ledger: Arc<dyn Ledger>,
    /// The `PgDb` behind `db` when it is Postgres; `None` for test connectors on `MockDb`. Wire
    /// files build Postgres-backed impls only from it and leave those slots unset without it.
    pub pg: Option<Arc<PgDb>>,
    /// The M06 `Units` snapshot `start` loads once from `pg` before wiring (CR-085 `PgUnits`);
    /// `None` without a `PgDb` handle.
    pub units: Option<Arc<CommodityUnits>>,
}

/// The settings, outbox and ledger impls `Deps` is built from.
#[derive(Clone)]
pub struct DepPorts {
    /// M04 settings snapshot.
    pub settings: Arc<dyn Settings>,
    /// M21 outbox.
    pub outbox: Arc<dyn Outbox>,
    /// M02 ledger.
    pub ledger: Arc<dyn Ledger>,
}

/// Unclean-restart probe read on the mon connection (ADR-018).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FenceProbe {
    /// `default_transaction_read_only` is on.
    pub read_only: bool,
    /// WAL end LSN of this node.
    pub wal_end: u64,
    /// Highest standby flush LSN, `None` with no standby connected.
    pub standby_flush: Option<u64>,
}

/// The node is fenced when it is read-only and its WAL end is behind the highest standby flush.
pub fn fenced(p: &FenceProbe) -> bool {
    p.read_only && p.standby_flush.is_some_and(|flush| p.wal_end < flush)
}

/// One `pg_stat_replication` row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standby {
    /// `application_name`.
    pub name: String,
    /// `state = 'streaming'`.
    pub streaming: bool,
    /// `flush_lsn`.
    pub flush_lsn: u64,
    /// `flush_lag` in ms, `None` when idle.
    pub flush_lag_ms: Option<u64>,
}

/// The dedicated non-pool `toolaah_mon` connection: the only path to `pg_stat_replication`.
pub trait Mon: Send + Sync {
    /// Read-only flag, WAL end and highest standby flush (ADR-018).
    fn fence_probe(&self) -> BoxFut<'_, FenceProbe>;
    /// `pg_current_wal_lsn()`.
    fn current_wal_lsn(&self) -> BoxFut<'_, u64>;
    /// `pg_stat_replication` rows.
    fn standbys(&self) -> BoxFut<'_, Vec<Standby>>;
}

/// Startup/UNKNOWN ack gate (M2): waits until enough standbys flushed `lsn`. Filled by U2.02.
pub trait AckGate: Send + Sync {
    /// Resolves once `lsn` is flushed on the standbys `db.sync_mode` needs; 3001 when stale.
    fn wait(&self, lsn: u64) -> BoxFut<'_, ()>;
}

/// SSE fan-out hub. Filled by U2.02.
pub trait SseHub: Send + Sync {
    /// Sends `event` with `data` to subscribers of `topic`; a full client is dropped.
    fn publish(&self, topic: &str, event: &str, data: &str);

    /// Subscribes to `topic`: the held events with `seq > after_seq` first, then live ones; with
    /// `None` only live ones. Dropping the handle frees the slot. The default is 3004 `BUSY`.
    fn subscribe(&self, topic: &str, after_seq: Option<i64>) -> Result<Subscription, Error> {
        let _ = (topic, after_seq);
        Err(Error::new(ErrorCode::Busy, "subscribe not supported"))
    }
}

/// Readiness inputs as atomics; `ack_gate` and the supervisors update them (04-lld/02-w2-standby §6).
#[derive(Debug, Default)]
pub struct Readiness {
    db_ok: AtomicBool,
    /// Monotonic micros + 1 of the last good quorum read; 0 = never.
    quorum_at: AtomicU64,
    streaming: AtomicBool,
    flush_lag_ms: AtomicU64,
    standbys_needed: AtomicU8,
    fenced: AtomicBool,
    unhealthy_workers: AtomicU32,
}

impl Readiness {
    /// DB reachable.
    pub fn set_db_ok(&self, ok: bool) {
        self.db_ok.store(ok, Ordering::Relaxed);
    }

    /// A quorum read succeeded at `at` on `Clock`.
    pub fn set_quorum_ok_at(&self, at: Mono) {
        let micros = u64::try_from(at.as_duration().as_micros()).unwrap_or(u64::MAX - 1);
        self.quorum_at.store(micros + 1, Ordering::Relaxed);
    }

    /// The `vps` standby is streaming.
    pub fn set_streaming(&self, streaming: bool) {
        self.streaming.store(streaming, Ordering::Relaxed);
    }

    /// Standby flush lag in ms.
    pub fn set_flush_lag_ms(&self, ms: u64) {
        self.flush_lag_ms.store(ms, Ordering::Relaxed);
    }

    /// Standbys `db.sync_mode` needs (0 for `async`).
    pub fn set_standbys_needed(&self, n: u8) {
        self.standbys_needed.store(n, Ordering::Relaxed);
    }

    /// Unclean-restart fence (ADR-018).
    pub fn set_fenced(&self, fenced: bool) {
        self.fenced.store(fenced, Ordering::Relaxed);
    }

    /// Whether the node is fenced.
    pub fn fenced(&self) -> bool {
        self.fenced.load(Ordering::Relaxed)
    }

    /// Workers that have not had a clean tick since their last panic.
    pub fn set_unhealthy_workers(&self, n: u32) {
        self.unhealthy_workers.store(n, Ordering::Relaxed);
    }

    /// The readiness rule at `now`, given whether the `ack` slot is filled.
    pub fn ready(&self, now: Mono, ack_set: bool) -> bool {
        let quorum_at = self.quorum_at.load(Ordering::Relaxed);
        let fresh = quorum_at != 0 && {
            let at = Duration::from_micros(quorum_at - 1);
            now.as_duration().saturating_sub(at) <= QUORUM_FRESH
        };
        let standby_ok = self.standbys_needed.load(Ordering::Relaxed) == 0
            || (self.streaming.load(Ordering::Relaxed)
                && self.flush_lag_ms.load(Ordering::Relaxed) <= MAX_FLUSH_LAG_MS);
        self.db_ok.load(Ordering::Relaxed)
            && fresh
            && standby_ok
            && !self.fenced()
            && self.unhealthy_workers.load(Ordering::Relaxed) == 0
            && ack_set
    }
}

/// CPU permits around `spawn_blocking`: `solver` (M11) and `render` (M15 + M28 parse).
#[derive(Debug)]
pub struct Cpu {
    /// M11 solver.
    pub solver: Semaphore,
    /// M15 render and M28 parse requests.
    pub render: Semaphore,
}

impl Default for Cpu {
    fn default() -> Cpu {
        Cpu {
            solver: Semaphore::new(1),
            render: Semaphore::new(1),
        }
    }
}

/// Takes a permit from `sem`, waiting at most `timeout` on `clock`; 3004 `BUSY` past it.
pub async fn acquire<'a>(
    sem: &'a Semaphore,
    clock: &dyn Clock,
    timeout: Duration,
) -> Result<SemaphorePermit<'a>, Error> {
    let now = clock.monotonic();
    let until = now.checked_add(timeout).unwrap_or(now);
    tokio::select! {
        permit = sem.acquire() => permit.map_err(|_| Error::new(ErrorCode::Busy, "cpu permits closed")),
        () = clock.sleep_until(until) => Err(Error::new(
            ErrorCode::Busy,
            format!("cpu permit not free within {} ms", timeout.as_millis()),
        )),
    }
}

/// Cloneable shutdown signal a worker can poll (`is_set`) and await (`wait`).
#[derive(Clone, Debug)]
pub struct Shutdown {
    rx: watch::Receiver<bool>,
}

impl Shutdown {
    /// A new signal and its sender.
    fn channel() -> (Arc<watch::Sender<bool>>, Shutdown) {
        let (tx, rx) = watch::channel(false);
        (Arc::new(tx), Shutdown { rx })
    }

    /// Whether shutdown has started.
    pub fn is_set(&self) -> bool {
        *self.rx.borrow()
    }

    /// Resolves once shutdown has started.
    pub async fn wait(&self) {
        let mut rx = self.rx.clone();
        // A dropped sender also ends the wait.
        let _ = rx.wait_for(|set| *set).await;
    }
}

/// The two task paths shutdown treats differently.
#[derive(Debug)]
struct Tasks {
    cancel_tx: Arc<watch::Sender<bool>>,
    cancel: Shutdown,
    claims: Mutex<JoinSet<Option<(String, i32)>>>,
    commits: Mutex<JoinSet<()>>,
}

macro_rules! ports {
    ($($field:ident, $setter:ident: $Trait:ident;)*) => {
        /// Port slot names, in `MODULE_PORTS` order.
        pub const PORTS: &[&str] = &[$(stringify!($Trait)),*];

        /// One slot per port; `None` until a wire file sets it.
        #[derive(Clone, Default)]
        pub struct Ports {
            $(
                #[doc = concat!("`", stringify!($Trait), "` slot.")]
                pub $field: Option<Arc<dyn $Trait>>,
            )*
        }

        impl Ports {
            /// Names of the slots still unset.
            fn unset(&self) -> Vec<&'static str> {
                let mut names = Vec::new();
                $(if self.$field.is_none() {
                    names.push(stringify!($Trait));
                })*
                names
            }
        }

        impl StateBuilder {
            $(
                #[doc = concat!("Sets the `", stringify!($Trait), "` slot.")]
                pub fn $setter(&mut self, port: Arc<dyn $Trait>) -> &mut StateBuilder {
                    self.ports.$field = Some(port);
                    self
                }
            )*
        }
    };
}

ports! {
    ledger, set_ledger: Ledger;
    idem, set_idem: Idem;
    settings, set_settings: Settings;
    party_service, set_party_service: PartyService;
    alias_matcher, set_alias_matcher: AliasMatcher;
    units, set_units: Units;
    pricing, set_pricing: Pricing;
    tax, set_tax: Tax;
    trade_service, set_trade_service: TradeService;
    stock_service, set_stock_service: StockService;
    alloc_engine, set_alloc_engine: AllocEngine;
    alloc_service, set_alloc_service: AllocService;
    excess_ledger, set_excess_ledger: ExcessLedger;
    doc_store, set_doc_store: DocStore;
    series, set_series: Series;
    render, set_render: Render;
    do_service, set_do_service: DoService;
    vault_delivery, set_vault_delivery: VaultDelivery;
    template_store, set_template_store: TemplateStore;
    delivery_service, set_delivery_service: DeliveryService;
    recon, set_recon: Recon;
    asks, set_asks: Asks;
    outbox, set_outbox: Outbox;
    notify, set_notify: Notify;
    wa_parse, set_wa_parse: WaParse;
    wa_flow, set_wa_flow: WaFlow;
    read, set_read: Read;
    sheet, set_sheet: Sheet;
    ingest, set_ingest: Ingest;
    ai_adapter, set_ai_adapter: AiAdapter;
    metrics, set_metrics: Metrics;
    note_service, set_note_service: NoteService;
    settle_service, set_settle_service: SettleService;
}

/// Collects the port slots, then `build`s the one `AppState`.
pub struct StateBuilder {
    ports: Ports,
    mocks: Vec<&'static str>,
    clock: Arc<dyn Clock>,
    db: Arc<dyn Db>,
    pg: Option<Arc<PgDb>>,
    pending_delivery: Option<Arc<Reports>>,
    contacts: Option<Arc<Contacts>>,
    trade_reader: Option<Arc<dyn TradeReader>>,
    trade_events: Option<Arc<dyn TradeEvents>>,
    invoice: Option<Arc<dyn InvoiceApi>>,
    ai_adapter_url: Option<String>,
    sync_mode: SyncMode,
    sync_standbys: Vec<String>,
    late_settle: Arc<OnceLock<Arc<dyn SettleService>>>,
    mon: Arc<dyn Mon>,
    shutdown_tx: Arc<watch::Sender<bool>>,
    shutdown: Shutdown,
}

impl StateBuilder {
    /// A builder with every slot unset and the sync config `vps` on `["vps"]`.
    pub fn new(clock: Arc<dyn Clock>, db: Arc<dyn Db>, mon: Arc<dyn Mon>) -> StateBuilder {
        let (shutdown_tx, shutdown) = Shutdown::channel();
        StateBuilder {
            ports: Ports::default(),
            mocks: Vec::new(),
            clock,
            db,
            pg: None,
            pending_delivery: None,
            contacts: None,
            trade_reader: None,
            trade_events: None,
            invoice: None,
            ai_adapter_url: None,
            sync_mode: SyncMode::Vps,
            sync_standbys: vec!["vps".to_owned()],
            late_settle: Arc::new(OnceLock::new()),
            mon,
            shutdown_tx,
            shutdown,
        }
    }

    /// Sets the `PgDb` handle the workers build their Postgres stores from.
    pub fn set_pg(&mut self, pg: Arc<PgDb>) -> &mut StateBuilder {
        self.pg = Some(pg);
        self
    }

    /// Sets the one pending-delivery report service (not a `PORTS` slot; prod does not check it).
    pub fn set_pending_delivery(&mut self, reports: Arc<Reports>) -> &mut StateBuilder {
        self.pending_delivery = Some(reports);
        self
    }

    /// Sets the contacts and send-switch cores `app.rs` step 10 mounts (CR-201; not a `PORTS` slot;
    /// prod does not check it).
    pub fn set_contacts(&mut self, contacts: Arc<Contacts>) -> &mut StateBuilder {
        self.contacts = Some(contacts);
        self
    }

    /// Sets the api `trade_reader` seam (not a `PORTS` slot; prod does not check it).
    pub fn set_trade_reader(&mut self, reader: Arc<dyn TradeReader>) -> &mut StateBuilder {
        self.trade_reader = Some(reader);
        self
    }

    /// Sets the api `trade_events` seam (not a `PORTS` slot; prod does not check it).
    pub fn set_trade_events(&mut self, events: Arc<dyn TradeEvents>) -> &mut StateBuilder {
        self.trade_events = Some(events);
        self
    }

    /// Sets the one invoice API the `/v1/invoices` routes use (CR-116; not a `PORTS` slot; prod
    /// does not check it).
    pub fn set_invoice(&mut self, api: Arc<dyn InvoiceApi>) -> &mut StateBuilder {
        self.invoice = Some(api);
        self
    }

    /// Sets the ai-adapter base URL (`ai_adapter.url`) `wire/wa_flow.rs` builds the `AiClient` from
    /// (CR-143; not a `PORTS` slot and not a `Deps` field).
    pub fn set_ai_adapter_url(&mut self, url: impl Into<String>) -> &mut StateBuilder {
        self.ai_adapter_url = Some(url.into());
        self
    }

    /// The ai-adapter base URL, if one was set (CR-143).
    pub fn ai_adapter_url(&self) -> Option<&str> {
        self.ai_adapter_url.as_deref()
    }

    /// Sets `db.sync_mode` and `db.sync_standbys` the `ack_gate` worker builds its gate from
    /// (CR-205; not a `PORTS` slot). Unset, they stay `vps` on `["vps"]`.
    pub fn set_sync(&mut self, mode: SyncMode, standbys: Vec<String>) -> &mut StateBuilder {
        self.sync_mode = mode;
        self.sync_standbys = standbys;
        self
    }

    /// The `WaFlow` slot, if a wire file set it (CR-203: `wire/pending_delivery.rs` wraps it).
    pub fn wa_flow(&self) -> Option<Arc<dyn WaFlow>> {
        self.ports.wa_flow.clone()
    }

    /// The `Idem` slot, if a wire file set it (CR-203: the `ReportFlow` claims on it).
    pub fn idem(&self) -> Option<Arc<dyn Idem>> {
        self.ports.idem.clone()
    }

    /// A `SettleService` forwarding to the late cell (CR-165; module doc); 3004 `BUSY` while
    /// [`StateBuilder::fill_late_settle_service`] has not run.
    pub fn late_settle_service(&self) -> Arc<dyn SettleService> {
        Arc::new(LateSettle(Arc::clone(&self.late_settle)))
    }

    /// Fills the late `SettleService` cell once; `false` if it was already filled.
    pub fn fill_late_settle_service(&self, settle: Arc<dyn SettleService>) -> bool {
        self.late_settle.set(settle).is_ok()
    }

    /// The app's shutdown signal, for a wire file whose impl must stop with the app.
    pub fn shutdown(&self) -> Shutdown {
        self.shutdown.clone()
    }

    /// Marks slot `port` (a [`PORTS`] name) as a mock; prod refuses it.
    pub fn mark_mock(&mut self, port: &'static str) -> &mut StateBuilder {
        if !self.mocks.contains(&port) {
            self.mocks.push(port);
        }
        self
    }

    /// The state; in prod, exit 4 listing every unset or mock port.
    pub fn build(self, mode: Mode) -> Result<AppState, StartError> {
        if mode == Mode::Prod {
            let mut bad: Vec<String> = self
                .ports
                .unset()
                .into_iter()
                .map(|p| format!("{p} (unset)"))
                .collect();
            bad.extend(self.mocks.iter().map(|p| format!("{p} (mock)")));
            if !bad.is_empty() {
                return Err(StartError::new(
                    4,
                    format!("prod needs a real impl for every port: {}", bad.join(", ")),
                ));
            }
        }
        let (cancel_tx, cancel) = Shutdown::channel();
        Ok(AppState {
            ports: Arc::new(self.ports),
            clock: self.clock,
            db: self.db,
            pg: self.pg,
            pending_delivery: self.pending_delivery,
            contacts: self.contacts,
            trade_reader: self.trade_reader,
            trade_events: self.trade_events,
            invoice: self.invoice,
            sync_mode: self.sync_mode,
            sync_standbys: self.sync_standbys.into(),
            mon: self.mon,
            cpu: Arc::new(Cpu::default()),
            ready: Arc::new(Readiness::default()),
            ack: Arc::new(OnceLock::new()),
            sse: Arc::new(OnceLock::new()),
            startup_l0: Arc::new(AtomicU64::new(0)),
            shutdown_tx: self.shutdown_tx,
            shutdown: self.shutdown,
            tasks: Arc::new(Tasks {
                cancel_tx,
                cancel,
                claims: Mutex::new(JoinSet::new()),
                commits: Mutex::new(JoinSet::new()),
            }),
        })
    }
}

/// The handle [`StateBuilder::late_settle_service`] returns.
struct LateSettle(Arc<OnceLock<Arc<dyn SettleService>>>);

impl LateSettle {
    fn get(&self) -> Result<&Arc<dyn SettleService>, Error> {
        self.0
            .get()
            .ok_or_else(|| Error::new(ErrorCode::Busy, "SettleService not wired"))
    }
}

// Hand-written `async_trait` shape: `async-trait` is a dev-dependency of core-bin only.
impl SettleService for LateSettle {
    fn qty_cut<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        trade: TradeId,
        expected: Option<Version>,
        cut: QtyCut,
    ) -> BoxFut<'async_trait, AskRef>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { self.get()?.qty_cut(ctx, trade, expected, cut).await })
    }

    fn confirm<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        ask: AskId,
        answer: String,
    ) -> BoxFut<'async_trait, (Settlement, Option<Note>)>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { self.get()?.confirm(ctx, ask, answer).await })
    }

    fn settlement_get<'life0, 'async_trait>(
        &'life0 self,
        id: SettlementId,
    ) -> BoxFut<'async_trait, Settlement>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { self.get()?.settlement_get(id).await })
    }

    fn settlement_list<'life0, 'async_trait>(&'life0 self) -> BoxFut<'async_trait, Vec<Settlement>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { self.get()?.settlement_list().await })
    }
}

/// Everything the app shares: ports, clock, db, mon handle, permits, readiness, `ack`, `sse`.
#[derive(Clone)]
pub struct AppState {
    /// Port slots as wired.
    pub ports: Arc<Ports>,
    /// The only time source.
    pub clock: Arc<dyn Clock>,
    /// M01 database.
    pub db: Arc<dyn Db>,
    /// The `PgDb` behind `db`, `None` on `MockDb`; the workers' Postgres stores use it.
    pub pg: Option<Arc<PgDb>>,
    /// The pending-delivery report service the HTTP route and the WA handler share; `None` unwired.
    pub pending_delivery: Option<Arc<Reports>>,
    /// The contacts and send-switch cores behind `/v1/parties/{id}/contacts` and `/send-switch`
    /// that `app.rs` step 10 mounts (CR-201); `None` unwired, and those paths answer 503 `3004`.
    pub contacts: Option<Arc<Contacts>>,
    /// The api `trade_reader` seam; `None` unwired.
    pub trade_reader: Option<Arc<dyn TradeReader>>,
    /// The api `trade_events` seam; `None` unwired.
    pub trade_events: Option<Arc<dyn TradeEvents>>,
    /// The invoice API behind the `/v1/invoices` and `/v1/wa/invoices/confirm` routes that
    /// `app.rs` step 10 mounts (CR-116, `PgInvoiceApi` with a `PgDb`); `None` unwired, and those
    /// paths answer 503 `3004`.
    pub invoice: Option<Arc<dyn InvoiceApi>>,
    sync_mode: SyncMode,
    sync_standbys: Arc<[String]>,
    /// Dedicated `toolaah_mon` connection.
    pub mon: Arc<dyn Mon>,
    /// CPU permits.
    pub cpu: Arc<Cpu>,
    /// Readiness inputs.
    pub ready: Arc<Readiness>,
    ack: Arc<OnceLock<Arc<dyn AckGate>>>,
    sse: Arc<OnceLock<Arc<dyn SseHub>>>,
    startup_l0: Arc<AtomicU64>,
    shutdown_tx: Arc<watch::Sender<bool>>,
    shutdown: Shutdown,
    tasks: Arc<Tasks>,
}

impl AppState {
    /// `db.sync_mode` as set with [`StateBuilder::set_sync`] (CR-205).
    pub fn sync_mode(&self) -> SyncMode {
        self.sync_mode
    }

    /// `db.sync_standbys` as set with [`StateBuilder::set_sync`] (CR-205).
    pub fn sync_standbys(&self) -> &[String] {
        &self.sync_standbys
    }

    /// Fills the `ack` slot once; `false` if it was already set.
    pub fn set_ack(&self, gate: Arc<dyn AckGate>) -> bool {
        self.ack.set(gate).is_ok()
    }

    /// Fills the `sse` slot once; `false` if it was already set.
    pub fn set_sse(&self, hub: Arc<dyn SseHub>) -> bool {
        self.sse.set(hub).is_ok()
    }

    /// Waits on the ack gate; 3001 while the slot is empty.
    pub async fn ack_wait(&self, lsn: u64) -> Result<(), Error> {
        match self.ack.get() {
            Some(gate) => gate.wait(lsn).await,
            None => Err(Error::new(ErrorCode::QuorumLost, "ack gate not running")),
        }
    }

    /// Publishes on the SSE hub; dropped while the slot is empty.
    pub fn publish(&self, topic: &str, event: &str, data: &str) {
        if let Some(hub) = self.sse.get() {
            hub.publish(topic, event, data);
        }
    }

    /// Subscribes on the SSE hub (see [`SseHub::subscribe`]); 3004 `BUSY` while the slot is empty.
    pub fn subscribe(&self, topic: &str, after_seq: Option<i64>) -> Result<Subscription, Error> {
        match self.sse.get() {
            Some(hub) => hub.subscribe(topic, after_seq),
            None => Err(Error::new(ErrorCode::Busy, "sse hub not running")),
        }
    }

    /// The readiness rule now.
    pub fn is_ready(&self) -> bool {
        self.ready
            .ready(self.clock.monotonic(), self.ack.get().is_some())
    }

    /// Records the startup ack L0 (`pg_current_wal_lsn()` at step 8).
    pub fn set_startup_l0(&self, lsn: u64) {
        self.startup_l0.store(lsn, Ordering::Relaxed);
    }

    /// The startup ack L0 for the ack gate.
    pub fn startup_l0(&self) -> u64 {
        self.startup_l0.load(Ordering::Relaxed)
    }

    /// The signal workers get in `spawn`.
    pub fn shutdown(&self) -> Shutdown {
        self.shutdown.clone()
    }

    /// Starts shutdown (SIGTERM, Ctrl-C, or a test).
    pub fn trigger_shutdown(&self) {
        self.shutdown_tx.send_replace(true);
    }

    /// Runs AI/parse `work` on the cancel path. On shutdown it is dropped at its next await and
    /// returns `claim`, its `(key, attempt_id)`, for `Idem::release_own`. Hand the COMMIT itself to
    /// [`AppState::spawn_commit`]: a task inside COMMIT is never cancelled.
    pub fn spawn_cancellable<F>(&self, claim: Option<(String, i32)>, work: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let cancel = self.tasks.cancel.clone();
        let mut set = lock(&self.tasks.claims);
        while set.try_join_next().is_some() {}
        set.spawn(async move {
            tokio::select! {
                () = work => None,
                () = cancel.wait() => claim,
            }
        });
    }

    /// Runs a detached COMMIT; shutdown waits for it (at most 20 s) and never cancels it.
    pub fn spawn_commit<F>(&self, commit: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let mut set = lock(&self.tasks.commits);
        while set.try_join_next().is_some() {}
        set.spawn(commit);
    }

    /// Cancels the AI/parse tasks and collects the claims they held, at most
    /// [`MAX_RELEASE_PAIRS`], until `deadline` on `Clock`.
    pub async fn cancel_tasks(&self, deadline: Mono) -> Vec<(String, i32)> {
        self.tasks.cancel_tx.send_replace(true);
        let mut set = std::mem::take(&mut *lock(&self.tasks.claims));
        let mut pairs = Vec::new();
        let sleep = self.clock.sleep_until(deadline);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                next = set.join_next() => match next {
                    Some(Ok(Some(pair))) if pairs.len() < MAX_RELEASE_PAIRS => pairs.push(pair),
                    Some(_) => {}
                    None => break,
                },
                () = &mut sleep => {
                    set.detach_all();
                    break;
                }
            }
        }
        pairs
    }

    /// Waits for the detached COMMITs until `deadline` on `Clock`; any still running is left to
    /// finish on its own, never aborted. `true` when all finished.
    pub async fn await_commits(&self, deadline: Mono) -> bool {
        let mut set = std::mem::take(&mut *lock(&self.tasks.commits));
        let sleep = self.clock.sleep_until(deadline);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                next = set.join_next() => if next.is_none() {
                    return true;
                },
                () = &mut sleep => {
                    set.detach_all();
                    return false;
                }
            }
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

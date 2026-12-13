#![cfg(feature = "test-clock")]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! M37 test-stack boot mode (CR-129, D-609).
//!
//! - **Gate.** Compiled only with the cargo feature `test-clock`, and used only by
//!   `app::start_test_stack` when the loaded `site.toml` has `site = "test"`. Prod and default
//!   builds never reach it: without the feature this module is empty, and with it any other site
//!   starts as a default build does (exit 4 on an unset slot).
//! - **Placeholders.** After `build(Mode::Test)`, [`fill_placeholders`] gives each port slot that
//!   is still unset an [`Unwired`] placeholder, if the slot is one of [`PLACEHOLDER_PORTS`]. Every
//!   placeholder method that returns the port `Error` answers 3004 `BUSY` (HTTP 503) with
//!   [`reason`]: `port <name> not wired in the test stack`; `WaParse` answers `ParseErr::Unknown`
//!   and `Ingest` `IngestErr::Corrupt`. A slot that is set is never replaced, and an unset slot
//!   outside that list exits 4 with nothing filled. The api `wa_outbox` seam gets the same
//!   placeholder under the name `wa_outbox`; `bridge_auth` stays unset (fail closed).
//! - **Ledger double.** Without injected `DepPorts`, [`stack_deps`] uses `deps_prod::prod_ledger`
//!   when it returns a ledger, and only while it fails the marked M02 double [`TestStackLedger`].
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in the ports crate.
#![allow(clippy::result_large_err)]

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use toolaah_api::routes::wa::WaOutboxSource;
use toolaah_clock::Clock;
use toolaah_db::db::PgDb;
use toolaah_ports::{
    AiAdapter, AiAttemptRow, AllotExtract, AskOpen, AskRef, Asks, Commodity, DoCreate, DoService,
    DoWarning, DocExtract, DocRef, DocVersion, Error, ErrorCode, ExtractRequest, ExtractResponse,
    InboundAck, Ingest, IngestErr, Intent, LatencyRow, Ledger, Metrics, NewEvent, Note, Notify,
    Page, PageReq, ParseCtx, ParseErr, QtyCut, Read, Recon, ReconFlag, SettleService, Settlement,
    SettlementId, Sheet, Trade, Tx, UnitQty, Units, VaultDelivery, VaultPack, VaultReceipt, WaAck,
    WaFlow, WaInbound, WaOutboxPage, WaParse, WriteCtx,
};
use toolaah_types::{AskId, CommodityId, DocId, EventSeq, OutboxId, Qty, TradeId, Version};

use crate::state::{BoxFut, DepPorts, Ports, StartError};

/// The exact reason a placeholder for port `name` answers with.
pub fn reason(name: &str) -> String {
    format!("port {name} not wired in the test stack")
}

fn busy(name: &str) -> Error {
    Error::new(ErrorCode::Busy, reason(name))
}

/// The placeholder behind every slot in [`PLACEHOLDER_PORTS`] and the api `wa_outbox` seam: no
/// state, no I/O, and every call fails with its port's [`reason`].
pub struct Unwired;

/// Async port methods written out as the `async_trait` expansion (`async-trait` is only a
/// dev-dependency here), each answering `busy($name)`.
macro_rules! busy_async {
    ($name:literal; $(fn $m:ident<$($l:lifetime),*>($($arg:tt)*) -> $r:ty;)*) => {$(
        fn $m<$($l,)* 'async_trait>($($arg)*) -> BoxFut<'async_trait, $r>
        where
            $($l: 'async_trait,)*
            Self: 'async_trait,
        {
            Box::pin(async { Err::<$r, Error>(busy($name)) })
        }
    )*};
}

impl Ledger for Unwired {
    busy_async! { "Ledger";
        fn append<'life0, 'life1>(&'life0 self, _: &'life1 mut Box<dyn Tx>, _: NewEvent) -> EventSeq;
        fn reverse<'life0, 'life1>(
            &'life0 self,
            _: &'life1 mut Box<dyn Tx>,
            _: EventSeq,
            _: NewEvent
        ) -> EventSeq;
        fn verify_chain<'life0>(&'life0 self) -> EventSeq;
    }
}

impl Units for Unwired {
    fn convert(&self, _: &UnitQty, _: &str) -> Result<Qty, Error> {
        Err(busy("Units"))
    }

    fn commodity(&self, _: CommodityId) -> Result<Commodity, Error> {
        Err(busy("Units"))
    }
}

impl DoService for Unwired {
    busy_async! { "DoService";
        fn checks<'life0, 'life1>(&'life0 self, _: &'life1 DoCreate) -> Option<DoWarning>;
        fn pack<'life0, 'life1>(&'life0 self, _: &'life1 WriteCtx, _: DoCreate) -> DocRef;
        fn approve<'life0, 'life1>(&'life0 self, _: &'life1 WriteCtx, _: DocId) -> DocRef;
    }
}

impl VaultDelivery for Unwired {
    busy_async! { "VaultDelivery";
        fn deliver<'life0>(&'life0 self, _: VaultPack) -> VaultReceipt;
    }
}

impl Recon for Unwired {
    busy_async! { "Recon";
        fn eod<'life0, 'life1>(&'life0 self, _: &'life1 WriteCtx, _: Vec<u8>) -> Vec<ReconFlag>;
        fn nightly<'life0>(&'life0 self) -> Vec<ReconFlag>;
    }
}

impl Asks for Unwired {
    busy_async! { "Asks";
        fn open<'life0>(&'life0 self, _: AskOpen) -> AskRef;
        fn answer<'life0, 'life1>(&'life0 self, _: &'life1 WriteCtx, _: AskId, _: String) -> ();
    }
}

impl Notify for Unwired {
    fn confirmation(&self, _: &Trade) -> Result<String, Error> {
        Err(busy("Notify"))
    }

    fn group_note(&self, _: ErrorCode) -> Result<String, Error> {
        Err(busy("Notify"))
    }

    fn file_send(&self, _: &DocVersion) -> Result<String, Error> {
        Err(busy("Notify"))
    }
}

impl WaParse for Unwired {
    fn parse(&self, _: &str, _: &ParseCtx) -> Result<Intent, ParseErr> {
        Err(ParseErr::Unknown)
    }
}

impl WaFlow for Unwired {
    busy_async! { "WaFlow";
        fn inbound<'life0>(&'life0 self, _: WaInbound, _: u32, _: u32) -> InboundAck;
    }
}

impl Read for Unwired {
    busy_async! { "Read";
        fn dashboard<'life0>(&'life0 self, _: PageReq) -> Page;
        fn status<'life0>(&'life0 self, _: PageReq) -> Page;
        fn pending<'life0>(&'life0 self, _: PageReq) -> Page;
        fn events<'life0>(
            &'life0 self,
            _: Option<String>,
            _: Option<i64>,
            _: PageReq
        ) -> Page;
    }
}

impl Sheet for Unwired {
    busy_async! { "Sheet";
        fn mirror<'life0>(&'life0 self, _: String) -> ();
        fn import<'life0, 'life1>(&'life0 self, _: &'life1 WriteCtx) -> ();
        fn shadow_diff<'life0>(&'life0 self) -> u32;
        fn rollback<'life0, 'life1>(&'life0 self, _: &'life1 WriteCtx) -> ();
    }
}

impl Ingest for Unwired {
    fn doc_extract(&self, _: &[u8]) -> Result<DocExtract, IngestErr> {
        Err(IngestErr::Corrupt)
    }

    fn allot_extract(&self, _: &[u8]) -> Result<AllotExtract, IngestErr> {
        Err(IngestErr::Corrupt)
    }
}

impl AiAdapter for Unwired {
    busy_async! { "AiAdapter";
        fn extract<'life0>(&'life0 self, _: ExtractRequest) -> ExtractResponse;
    }
}

impl Metrics for Unwired {
    busy_async! { "Metrics";
        fn latency<'life0>(&'life0 self, _: LatencyRow) -> ();
        fn rss<'life0>(&'life0 self, _: String, _: i64) -> ();
        fn ai_cost<'life0>(&'life0 self, _: AiAttemptRow) -> ();
    }
}

impl SettleService for Unwired {
    busy_async! { "SettleService";
        fn qty_cut<'life0, 'life1>(
            &'life0 self,
            _: &'life1 WriteCtx,
            _: TradeId,
            _: Option<Version>,
            _: QtyCut
        ) -> AskRef;
        fn confirm<'life0, 'life1>(
            &'life0 self,
            _: &'life1 WriteCtx,
            _: AskId,
            _: String
        ) -> (Settlement, Option<Note>);
        fn settlement_get<'life0>(&'life0 self, _: SettlementId) -> Settlement;
        fn settlement_list<'life0>(&'life0 self) -> Vec<Settlement>;
    }
}

impl WaOutboxSource for Unwired {
    fn outbox(&self, _: Option<String>, _: u32) -> BoxFut<'_, WaOutboxPage> {
        Box::pin(async { Err::<WaOutboxPage, Error>(busy("wa_outbox")) })
    }

    fn ack(&self, _: OutboxId, _: WaAck) -> BoxFut<'_, ()> {
        Box::pin(async { Err::<(), Error>(busy("wa_outbox")) })
    }
}

/// `$b`; lets a `$(...)?` group over `$a` emit an outer metavariable once.
macro_rules! second {
    ($a:tt, $b:expr) => {
        $b
    };
}

/// Every `state::PORTS` slot, in that order; `=> Unwired` marks the slots that get a placeholder.
macro_rules! slots {
    ($($field:ident: $Name:ident $(=> $place:ident)?;)*) => {
        /// The `PORTS` name of every slot [`fill_placeholders`] looks at, in `PORTS` order.
        pub const SLOTS: &[&str] = &[$(stringify!($Name)),*];

        /// The slots that get a placeholder when unset, in `PORTS` order.
        pub const PLACEHOLDER_PORTS: &[&str] = &[$($(second!($place, stringify!($Name)),)?)*];

        /// Fills each unset slot of [`PLACEHOLDER_PORTS`] with [`Unwired`] and returns the filled
        /// names in `PORTS` order; a set slot is never replaced. Any other unset slot exits 4 and
        /// nothing is filled.
        pub fn fill_placeholders(ports: &mut Ports) -> Result<Vec<&'static str>, StartError> {
            let mut missing: Vec<&str> = Vec::new();
            $(
                let place: &[&str] = &[$(stringify!($place))?];
                if ports.$field.is_none() && place.is_empty() {
                    missing.push(stringify!($Name));
                }
            )*
            if !missing.is_empty() {
                return Err(StartError::new(
                    4,
                    format!("test stack: no placeholder for unset port(s): {}", missing.join(", ")),
                ));
            }
            let mut filled = Vec::new();
            $($(if ports.$field.is_none() {
                ports.$field = Some(Arc::new($place));
                filled.push(stringify!($Name));
            })?)*
            Ok(filled)
        }
    };
}

slots! {
    ledger: Ledger => Unwired;
    idem: Idem;
    settings: Settings;
    party_service: PartyService;
    alias_matcher: AliasMatcher;
    units: Units => Unwired;
    pricing: Pricing;
    tax: Tax;
    trade_service: TradeService;
    stock_service: StockService;
    alloc_engine: AllocEngine;
    alloc_service: AllocService;
    excess_ledger: ExcessLedger;
    doc_store: DocStore;
    series: Series;
    render: Render;
    do_service: DoService => Unwired;
    vault_delivery: VaultDelivery => Unwired;
    template_store: TemplateStore;
    delivery_service: DeliveryService;
    recon: Recon => Unwired;
    asks: Asks => Unwired;
    outbox: Outbox;
    notify: Notify => Unwired;
    wa_parse: WaParse => Unwired;
    wa_flow: WaFlow => Unwired;
    read: Read => Unwired;
    sheet: Sheet => Unwired;
    ingest: Ingest => Unwired;
    ai_adapter: AiAdapter => Unwired;
    metrics: Metrics => Unwired;
    note_service: NoteService;
    settle_service: SettleService => Unwired;
}

/// Marked M02 ledger test double (mock): numbers each append from an atomic counter and writes no
/// row, as `tests/common`'s `SeqLedger` does. Test-stack only: [`stack_deps`] uses it in the
/// `test-clock` + `site = "test"` mode, and only while `deps_prod::prod_ledger` fails (D-608,
/// CR-128 #800: since it merged, only a build without the `postgres` feature). It must never be
/// reachable from a prod or default build; without the `test-clock` feature it is not compiled.
#[derive(Default)]
pub struct TestStackLedger(AtomicI64);

// Written out as the `async_trait` expansion: `async-trait` is only a dev-dependency here.
impl Ledger for TestStackLedger {
    fn append<'life0, 'life1, 'async_trait>(
        &'life0 self,
        _: &'life1 mut Box<dyn Tx>,
        _: NewEvent,
    ) -> BoxFut<'async_trait, EventSeq>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let seq = self.0.fetch_add(1, Ordering::Relaxed) + 1;
        Box::pin(async move { Ok(EventSeq::new(seq)) })
    }

    fn reverse<'life0, 'life1, 'async_trait>(
        &'life0 self,
        tx: &'life1 mut Box<dyn Tx>,
        _: EventSeq,
        event: NewEvent,
    ) -> BoxFut<'async_trait, EventSeq>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        self.append(tx, event)
    }

    fn verify_chain<'life0, 'async_trait>(&'life0 self) -> BoxFut<'async_trait, EventSeq>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        let seq = self.0.load(Ordering::Relaxed);
        Box::pin(async move { Ok(EventSeq::new(seq)) })
    }
}

/// Step 6 in test-stack mode without injected `DepPorts`: `deps_prod::prod_ledger` when it returns
/// a ledger, else [`TestStackLedger`] with one WARN line, then `deps_prod::prod_deps_with`.
pub async fn stack_deps(pg: &Arc<PgDb>, clock: Arc<dyn Clock>) -> Result<DepPorts, StartError> {
    let ledger = match crate::deps_prod::prod_ledger(pg) {
        Ok(ledger) => ledger,
        Err(e) => {
            eprintln!("toolaah-core-bin: WARN ledger (M02): test-stack test double in use ({e})");
            Arc::new(TestStackLedger::default()) as Arc<dyn Ledger>
        }
    };
    crate::deps_prod::prod_deps_with(pg, clock, ledger).await
}

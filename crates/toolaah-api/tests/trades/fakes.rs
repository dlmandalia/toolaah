//! Hand-written fakes for the U1.59 trades tests: service, reader and event source.
//! Each counts its calls and records the arguments; clones share state.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use tokio::sync::mpsc;
use toolaah_api::routes::trades::{
    AllottedBar, TradeEvent, TradeEvents, TradeReader, TradeStock, TradeView, TradesState,
};
use toolaah_ports::{
    Commodity, Error, IstDate, PricingType, ReallotState, Side, Trade, TradeCreate, TradePatch,
    TradeService, UnitQty, WriteCtx,
};
use toolaah_read::trade_view;
use toolaah_types::{CommodityId, Money, PartyId, Qty, TradeId, Version};

/// One recorded `TradeService` call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    Create(WriteCtx, TradeCreate),
    Edit(WriteCtx, TradeId, Version, TradePatch),
    Fix(WriteCtx, TradeId, Version, Money),
    Cancel(WriteCtx, TradeId, Version),
    Total(WriteCtx, TradeId, Version, u32),
    More(WriteCtx, TradeId, u32),
    SideFix(WriteCtx, TradeId, Version, Side),
}

/// `TradeService` fake: records every call and answers each with `result`.
#[derive(Clone)]
pub struct FakeService {
    calls: Arc<Mutex<Vec<Call>>>,
    result: Result<Trade, Error>,
}

impl FakeService {
    pub fn new(result: Result<Trade, Error>) -> FakeService {
        FakeService {
            calls: Arc::default(),
            result,
        }
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    #[allow(clippy::result_large_err)]
    fn record(&self, call: Call) -> Result<Trade, Error> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
        self.result.clone()
    }
}

#[async_trait]
impl TradeService for FakeService {
    async fn create(&self, ctx: &WriteCtx, body: TradeCreate) -> Result<Trade, Error> {
        self.record(Call::Create(ctx.clone(), body))
    }

    async fn edit(
        &self,
        ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
        patch: TradePatch,
    ) -> Result<Trade, Error> {
        self.record(Call::Edit(ctx.clone(), id, expected, patch))
    }

    async fn fix(
        &self,
        ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
        mcx_paise: Money,
    ) -> Result<Trade, Error> {
        self.record(Call::Fix(ctx.clone(), id, expected, mcx_paise))
    }

    async fn cancel(&self, ctx: &WriteCtx, id: TradeId, expected: Version) -> Result<Trade, Error> {
        self.record(Call::Cancel(ctx.clone(), id, expected))
    }

    async fn total(
        &self,
        ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
        peti: u32,
    ) -> Result<Trade, Error> {
        self.record(Call::Total(ctx.clone(), id, expected, peti))
    }

    async fn more(&self, ctx: &WriteCtx, id: TradeId, peti: u32) -> Result<Trade, Error> {
        self.record(Call::More(ctx.clone(), id, peti))
    }

    async fn side_fix(
        &self,
        ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
        side: Side,
    ) -> Result<Trade, Error> {
        self.record(Call::SideFix(ctx.clone(), id, expected, side))
    }
}

/// `TradeReader` fake: records each id read and answers with `result`.
#[derive(Clone)]
pub struct FakeReader {
    calls: Arc<Mutex<Vec<TradeId>>>,
    result: Result<Trade, Error>,
}

impl FakeReader {
    pub fn new(result: Result<Trade, Error>) -> FakeReader {
        FakeReader {
            calls: Arc::default(),
            result,
        }
    }

    pub fn calls(&self) -> Vec<TradeId> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl TradeReader for FakeReader {
    fn get(&self, id: TradeId) -> Pin<Box<dyn Future<Output = Result<Trade, Error>> + Send + '_>> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(id);
        let result = self.result.clone();
        Box::pin(async move { result })
    }
}

/// CR-121 `TradeReader` fake that overrides `get_view`: the trade plus a `TradeStock` built by
/// `toolaah_read::trade_view::build` (the real `toolaah_stock::peti::peti_count`) from
/// `commodity`, the trade's qty and the bars allotted so far. Records each id read, by either
/// method.
#[derive(Clone)]
pub struct StockReader {
    calls: Arc<Mutex<Vec<TradeId>>>,
    trade: Trade,
    commodity: Commodity,
    bars: Arc<Mutex<Vec<trade_view::AllottedBar>>>,
}

impl StockReader {
    pub fn new(trade: Trade, commodity: Commodity) -> StockReader {
        StockReader {
            calls: Arc::default(),
            trade,
            commodity,
            bars: Arc::default(),
        }
    }

    /// Allots `bar` to the trade: later reads list it.
    pub fn allot(&self, bar: trade_view::AllottedBar) {
        self.bars
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(bar);
    }

    pub fn calls(&self) -> Vec<TradeId> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn record(&self, id: TradeId) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(id);
    }
}

impl TradeReader for StockReader {
    fn get(&self, id: TradeId) -> Pin<Box<dyn Future<Output = Result<Trade, Error>> + Send + '_>> {
        self.record(id);
        let trade = self.trade.clone();
        Box::pin(async move { Ok(trade) })
    }

    fn get_view(
        &self,
        id: TradeId,
    ) -> Pin<Box<dyn Future<Output = Result<TradeView, Error>> + Send + '_>> {
        self.record(id);
        let bars = self
            .bars
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let view =
            trade_view::build(&self.commodity, self.trade.qty.value, bars).map(|v| TradeView {
                trade: self.trade.clone(),
                stock: Some(TradeStock {
                    peti_count: v.peti_count,
                    allotted_bars: v
                        .allotted_bars
                        .into_iter()
                        .map(|b| AllottedBar {
                            bar_id: b.bar_id,
                            bar_no: b.bar_no,
                            weight: b.weight,
                        })
                        .collect(),
                }),
            });
        Box::pin(async move { view })
    }
}

/// The 0001 silver row: base unit kg, one peti is 30 kg (`package_qty` 300000).
pub fn silver() -> Commodity {
    let mut c = Commodity::new(
        CommodityId::new(1),
        "silver",
        "Silver",
        "kg",
        Qty::from_e4(10),
        true,
        Version::new(1),
    );
    c.display_dp = Some(4);
    c.package_name = Some("peti".to_owned());
    c.package_qty = Some(Qty::from_e4(300_000));
    c
}

/// The 0001 gold row: base unit g, no package.
pub fn gold() -> Commodity {
    Commodity::new(
        CommodityId::new(2),
        "gold",
        "Gold",
        "g",
        Qty::from_e4(10_000),
        true,
        Version::new(1),
    )
}

/// Recorded `subscribe(id, after_seq)` arguments.
type Subscribes = Arc<Mutex<Vec<(TradeId, Option<i64>)>>>;

/// `TradeEvents` fake: records `(id, after_seq)` per subscribe, sends `events` into a fresh
/// channel and closes it, or keeps the sender alive when `hold` is set. `fail` answers `Err`.
#[derive(Clone)]
pub struct FakeEvents {
    calls: Subscribes,
    events: Vec<TradeEvent>,
    hold: bool,
    held: Arc<Mutex<Vec<mpsc::Sender<TradeEvent>>>>,
    fail: Option<Error>,
}

impl FakeEvents {
    pub fn new(events: Vec<TradeEvent>) -> FakeEvents {
        FakeEvents {
            calls: Arc::default(),
            events,
            hold: false,
            held: Arc::default(),
            fail: None,
        }
    }

    /// Keeps every stream open until the fake drops.
    pub fn holding() -> FakeEvents {
        FakeEvents {
            hold: true,
            ..FakeEvents::new(Vec::new())
        }
    }

    pub fn failing(err: Error) -> FakeEvents {
        FakeEvents {
            fail: Some(err),
            ..FakeEvents::new(Vec::new())
        }
    }

    pub fn calls(&self) -> Vec<(TradeId, Option<i64>)> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl TradeEvents for FakeEvents {
    fn subscribe(
        &self,
        id: TradeId,
        after_seq: Option<i64>,
    ) -> Result<mpsc::Receiver<TradeEvent>, Error> {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((id, after_seq));
        if let Some(err) = &self.fail {
            return Err(err.clone());
        }
        let (tx, rx) = mpsc::channel(self.events.len().max(1));
        for ev in &self.events {
            assert!(
                tx.try_send(ev.clone()).is_ok(),
                "channel sized for every event"
            );
        }
        if self.hold {
            self.held
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(tx);
        }
        Ok(rx)
    }
}

/// The three fakes and the state built from them.
pub struct Harness {
    pub service: FakeService,
    pub reader: FakeReader,
    pub events: FakeEvents,
    pub state: TradesState,
}

impl Harness {
    pub fn new(service: FakeService, reader: FakeReader, events: FakeEvents) -> Harness {
        let state = TradesState::new(
            Arc::new(service.clone()),
            Arc::new(reader.clone()),
            Arc::new(events.clone()),
        );
        Harness {
            service,
            reader,
            events,
            state,
        }
    }

    /// Service and reader both answer `result`; no events.
    pub fn answering(result: Result<Trade, Error>) -> Harness {
        Harness::new(
            FakeService::new(result.clone()),
            FakeReader::new(result),
            FakeEvents::new(Vec::new()),
        )
    }
}

/// The trade in `contracts/fixtures/endpoints/getTrade/response.json`.
pub fn fixture_trade() -> Trade {
    let mut body = TradeCreate::new(
        Side::Buy,
        PricingType::FixedMcx,
        "standard",
        PartyId::new(7),
        CommodityId::new(1),
        UnitQty::new(Qty::from_e4(300_000), "kg"),
    );
    body.premium_paise = Some(Money::from_paise(50_000));
    body.mcx_paise = Some(Money::from_paise(15_016_900));
    body.promised_date = Some(IstDate {
        year: 2026,
        month: 12,
        day: 1,
    });
    Trade::new(
        TradeId::new(101),
        "T-0101",
        Version::new(2),
        ReallotState::Done,
        body,
    )
}

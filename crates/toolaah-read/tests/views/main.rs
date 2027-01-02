//! U1.65 M26 `views` tests: `ReadViews` over `MemStore` and a mocked provider (AT-FR-33-a); the
//! CR-224 attention items (`cr224.rs`).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the mock signatures trip
// result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_33;
mod cr224;
mod errors;
mod json;
mod port;

use std::future::Future;
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use toolaah_ports::{Error, IstDate, MockRead, Page};
use toolaah_read::views::{
    Attention, DashboardKey, DashboardRow, MemStore, PendingRow, ReadStore, Side, TradeRecord,
};

/// Runs a future that never waits; store and mock futures are ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

pub const fn day(year: i32, month: u8, day: u8) -> IstDate {
    IstDate { year, month, day }
}

/// A trade record with no price (`OPEN_PRICED` state), not void, nothing delivered, fully allocated
/// (so no CR-224 `delivery_ready` item), silver (commodity 1, `kg`), party `P-<counterparty_id>`.
pub fn trade(
    trade_id: i64,
    side: Side,
    counterparty_id: i64,
    qty: i64,
    trade_day: IstDate,
) -> TradeRecord {
    TradeRecord {
        trade_id,
        side,
        counterparty_id,
        commodity_id: 1,
        qty,
        gst_incl_price_paise: None,
        void: false,
        trade_day,
        r#ref: format!("T-{trade_id}"),
        promised_date: None,
        delivered_qty: 0,
        open_unpriced: false,
        allocated_qty: qty,
        party_name: format!("P-{counterparty_id}"),
        commodity_code: "silver".into(),
        unit_code: "kg".into(),
    }
}

/// The AT-FR-33-a fixture; `evidence/U1.65/check_sql.sh` loads the same rows into PostgreSQL.
pub fn fixture() -> Vec<TradeRecord> {
    let priced = |mut t: TradeRecord, price: i64| {
        t.gst_incl_price_paise = Some(price);
        t
    };
    let mut t1 = priced(trade(1, Side::Buy, 1, 100_000, day(2026, 10, 3)), 7_000_000);
    t1.r#ref = "B-1".into();
    t1.promised_date = Some(day(2026, 10, 10));
    t1.delivered_qty = 30_000;
    let mut t2 = priced(trade(2, Side::Sell, 1, 40_000, day(2026, 10, 7)), 7_100_000);
    t2.r#ref = "S-1".into();
    t2.delivered_qty = 40_000;
    let mut t3 = priced(trade(3, Side::Buy, 1, 50_000, day(2026, 10, 9)), 7_000_000);
    t3.r#ref = "B-2".into();
    t3.void = true;
    let mut t4 = trade(4, Side::Buy, 1, 10_000, day(2026, 10, 15));
    t4.r#ref = "B-3".into();
    let mut t5 = priced(
        trade(5, Side::Sell, 2, 25_000, day(2026, 10, 20)),
        7_000_001,
    );
    t5.r#ref = "S-2".into();
    let mut t6 = priced(trade(6, Side::Buy, 1, 30_000, day(2026, 11, 2)), 7_000_000);
    t6.r#ref = "B-4".into();
    t6.delivered_qty = 10_000;
    vec![t1, t2, t3, t4, t5, t6]
}

/// Store that counts calls and either forwards to a `MemStore` or fails with `fail`.
pub struct CountingStore {
    pub inner: MemStore,
    pub fail: Option<Error>,
    pub calls: AtomicUsize,
}

impl CountingStore {
    pub fn new(inner: MemStore) -> CountingStore {
        CountingStore {
            inner,
            fail: None,
            calls: AtomicUsize::new(0),
        }
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

// ReadStore has exactly these three read methods and no write method, so no write path exists to count.
#[async_trait]
impl ReadStore for CountingStore {
    async fn dashboard_rows(
        &self,
        after: Option<DashboardKey>,
        n: usize,
    ) -> Result<Vec<DashboardRow>, Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match &self.fail {
            Some(e) => Err(e.clone()),
            None => self.inner.dashboard_rows(after, n).await,
        }
    }

    async fn pending_rows(&self, after: Option<i64>, n: usize) -> Result<Vec<PendingRow>, Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match &self.fail {
            Some(e) => Err(e.clone()),
            None => self.inner.pending_rows(after, n).await,
        }
    }

    async fn attention(&self, after_delivery: Option<i64>, n: usize) -> Result<Attention, Error> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        match &self.fail {
            Some(e) => Err(e.clone()),
            None => self.inner.attention(after_delivery, n).await,
        }
    }
}

/// A provider whose methods all fail the test if called.
pub fn provider_unused() -> MockRead {
    let mut provider = MockRead::new();
    provider.expect_dashboard().never();
    provider.expect_status().never();
    provider.expect_pending().never();
    provider.expect_events().never();
    provider
}

/// A page built field by field (`Page` is `non_exhaustive`).
pub fn make_page(items: &[&str], next_cursor: Option<&str>) -> Page {
    let mut page = Page::default();
    page.items = items.iter().map(|s| s.to_string()).collect();
    page.next_cursor = next_cursor.map(str::to_string);
    page
}

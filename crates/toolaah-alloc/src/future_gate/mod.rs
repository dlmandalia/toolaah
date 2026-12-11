//! M12 FUTURE gate: a sale gets no bars and no writes until its delivery day (FR-124, SC-15, G13).
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::sync::Arc;

use toolaah_ports::{Clock, Error, IstDate};
use toolaah_types::TradeId;

/// `trade_delivery_v.status` (sql/0003).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryStatus {
    /// `OPEN`.
    Open,
    /// `PART_DELIVERED`.
    PartDelivered,
    /// `DELIVERED`.
    Delivered,
}

/// One sell trade as the gate sees it (sql/0003 `trade`, `trade_delivery_v`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateTrade {
    /// `trade.id`.
    pub id: TradeId,
    /// `trade.promised_date`; `None` is HOLD (B9).
    pub promised_date: Option<IstDate>,
    /// `trade_delivery_v.pending`.
    pub pending: i64,
    /// `trade_delivery_v.status`.
    pub status: DeliveryStatus,
    /// `trade.void`.
    pub void: bool,
}

/// Rows of one gate run and the IST date the run used (F16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Eligible {
    /// The run's `Clock::today_ist`, read once.
    pub today: IstDate,
    /// Trades that may be allotted today.
    pub trades: Vec<GateTrade>,
}

/// Why `FutureGate::guard_one` did not allot; a skip is not an error (FR-124).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// The delivery day is after today.
    Future,
    /// No `promised_date` (B9).
    Hold,
    /// Void, nothing pending, or `DELIVERED`.
    NotOpen,
    /// No such sell trade.
    NotFound,
}

/// Result of a guarded single-trade allot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GateOutcome<T> {
    /// The trade was due and `allot` ran.
    Allotted(T),
    /// `allot` did not run.
    Skipped(SkipReason),
}

/// True when the delivery day has come: `promised_date <= today` (G13). HOLD is never due.
pub fn is_due(promised_date: Option<IstDate>, today: IstDate) -> bool {
    promised_date.is_some_and(|d| d <= today)
}

fn is_open(t: &GateTrade) -> bool {
    !t.void
        && t.pending > 0
        && matches!(
            t.status,
            DeliveryStatus::Open | DeliveryStatus::PartDelivered
        )
}

/// The full G13 predicate (04-lld/05-delta-v027-notes): not void, `pending > 0`, `OPEN` or
/// `PART_DELIVERED`, and due today.
pub fn is_allottable(t: &GateTrade, today: IstDate) -> bool {
    is_open(t) && is_due(t.promised_date, today)
}

/// Reads the gate needs (04-lld/05-delta-v027-notes G13; no new `promised_date` index).
pub trait FutureGateStore: Send + Sync {
    /// Sell trades M12 may scan today: `trade_delivery_v` joined to `trade` where `pending > 0 AND
    /// status IN ('OPEN','PART_DELIVERED') AND side = 'sell' AND NOT void AND promised_date <= $1`
    /// (`$1` = `today`). Rows with no `promised_date` are HOLD and not returned (B9).
    fn due_sell_trades(
        &self,
        today: IstDate,
    ) -> impl Future<Output = Result<Vec<GateTrade>, Error>> + Send;
    /// The sell trade `id` (`side = 'sell'`) with its `trade_delivery_v` row, whatever its date,
    /// void flag or status; `None` when there is no such sell trade.
    fn sell_trade(
        &self,
        id: TradeId,
    ) -> impl Future<Output = Result<Option<GateTrade>, Error>> + Send;
}

/// M12 FUTURE gate (04-lld/05-delta-v027-layout §1: "M12 skips FUTURE").
pub struct FutureGate<S: FutureGateStore> {
    clock: Arc<dyn Clock>,
    store: S,
}

impl<S: FutureGateStore> FutureGate<S> {
    /// Builds the gate from the clock port and its store.
    pub fn new(clock: Arc<dyn Clock>, store: S) -> FutureGate<S> {
        FutureGate { clock, store }
    }

    /// Trades M12 may allot today; the gate re-applies G13 to whatever the store returns.
    pub async fn eligible(&self) -> Result<Eligible, Error> {
        let today = self.clock.today_ist();
        let mut trades = self.store.due_sell_trades(today).await?;
        trades.retain(|t| is_allottable(t, today));
        Ok(Eligible { today, trades })
    }

    /// Runs `allot` for trade `id` only when it is allottable today; otherwise skips with no call.
    pub async fn guard_one<T, F, Fut>(&self, id: TradeId, allot: F) -> Result<GateOutcome<T>, Error>
    where
        F: FnOnce(GateTrade, IstDate) -> Fut,
        Fut: Future<Output = Result<T, Error>>,
    {
        let today = self.clock.today_ist();
        let Some(t) = self.store.sell_trade(id).await? else {
            return Ok(GateOutcome::Skipped(SkipReason::NotFound));
        };
        if !is_open(&t) {
            return Ok(GateOutcome::Skipped(SkipReason::NotOpen));
        }
        match t.promised_date {
            None => Ok(GateOutcome::Skipped(SkipReason::Hold)),
            Some(d) if d > today => Ok(GateOutcome::Skipped(SkipReason::Future)),
            Some(_) => allot(t, today).await.map(GateOutcome::Allotted),
        }
    }
}

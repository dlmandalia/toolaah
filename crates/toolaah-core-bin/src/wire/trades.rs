//! ORDER: 10
//! Wires trades and parties. Seed created by U0.9; owned by U2.04; Postgres slots by U2.00z.
//!
//! Unit row (04-lld/02-w2-wiring §2): `TradeService` (M09), `PartyService` + `AliasMatcher` (M05),
//! `Pricing` (M07), `Tax` (M08). `AliasMatcher` is the M05 `ExactAliasMatcher` over an empty
//! snapshot (no I/O at wire time), `Pricing` is the M07 `PriceCalc` (CR-109) and `Tax` is the M08
//! `TaxCalc`. `PartyService` is the U2.00a `PgPartyService` on the `PgDb` writes pool (CR-117), set
//! only when `Deps.pg` is present.
//! With `Deps.pg` this unit also sets the M03 `Idem` slot (CR-108): one `IdemService` over
//! `PgClaimStore` on `idempotency_key`, route `REST_ROUTE`, on the reads pool; and `TradeService`,
//! the `PgTradeService` over `PgTrade` with that `Idem`. Without `Deps.pg` both stay unset (mock in
//! test, exit 4 in prod); the in-memory claim store is never the prod `Idem`.
//!
//! CR-115: with `Deps.pg` this unit also sets the api seams `trade_reader` and `trade_events` (two
//! non-`PORTS` slots, as `pending_delivery`), so `/v1/trades*` are mounted; without it both stay
//! unset and `/trades*` answer 503 `3004`.
//! - `PgTradeReader` reads one trade with `PgTrade::get` on the same `PgTrade` (reads pool): the
//!   current `version` and 1003 for an unknown id. CR-189 (D-669): `reallot_state` is the derived
//!   M12 state from `toolaah_alloc::pg::reallot_state` on the reads pool at that version (`PENDING`
//!   while a `reallot` outbox row for the trade at or above it is `NEW` or `CLAIMED`, else `DONE`),
//!   not the `Done` of `PgTrade::get`; an error from it is returned unchanged.
//!   CR-152 (D-604; FR-125): its `get_view` adds `peti_count` and `allotted_bars` from the CR-121
//!   `PgTradeView` on the same reads pool, mapped field for field (no peti arithmetic or bar
//!   filtering here). It reads the trade first, then the view; an error from either is returned
//!   unchanged. The two are separate read transactions, not one snapshot: a trade gone between
//!   them gives `NOT_FOUND` from `PgTradeView`, so the response is still 404 / 1003.
//! - `OpenTradeEvents` opens the stream and never sends an event: no stored per-trade re-allot
//!   event with a seq exists to replay or follow. `subscribe` is synchronous, so it makes no DB call
//!   and an unknown trade id also gets the open stream (no `NOT_FOUND`). The sender is held, with no
//!   DB connection, until the client goes or app shutdown starts; then the SSE body ends, so an open
//!   stream never holds up the HTTP drain. Both gaps are in evidence/CR-115/defects.md.

#[cfg(feature = "postgres")]
use std::future::Future;
#[cfg(feature = "postgres")]
use std::pin::Pin;
use std::sync::Arc;

#[cfg(feature = "postgres")]
use sqlx::PgPool;
#[cfg(feature = "postgres")]
use tokio::sync::mpsc;
#[cfg(feature = "postgres")]
use toolaah_alloc::pg::reallot_state;
#[cfg(feature = "postgres")]
use toolaah_api::routes::trades::{
    AllottedBar, TradeEvent, TradeEvents, TradeReader, TradeStock, TradeView,
};
#[cfg(feature = "postgres")]
use toolaah_idem::idem::{IdemService, PgClaimStore, REST_ROUTE};
use toolaah_party::numbers_alias::ExactAliasMatcher;
#[cfg(feature = "postgres")]
use toolaah_party::pg::PgPartyService;
#[cfg(feature = "postgres")]
use toolaah_ports::{Error, Trade};
use toolaah_pricing::calc::PriceCalc;
#[cfg(feature = "postgres")]
use toolaah_read::trade_view::PgTradeView;
use toolaah_tax::tax::TaxCalc;
#[cfg(feature = "postgres")]
use toolaah_trade::pg::{PgTrade, PgTradeService};
#[cfg(feature = "postgres")]
use toolaah_types::TradeId;

#[cfg(feature = "postgres")]
use crate::state::Shutdown;
use crate::state::{Deps, StateBuilder};

/// Sets this unit's port slots from `deps`; no I/O (the pools are lazy).
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    b.set_alias_matcher(Arc::new(ExactAliasMatcher::default()));
    b.set_pricing(Arc::new(PriceCalc));
    b.set_tax(Arc::new(TaxCalc));
    #[cfg(feature = "postgres")]
    if let Some(pg) = &deps.pg {
        b.set_party_service(Arc::new(PgPartyService::new(pg.writes().clone())));
        let store = PgClaimStore::new(pg.reads().clone(), deps.clock.clone(), REST_ROUTE);
        let idem = Arc::new(IdemService::new(deps.clock.clone(), Arc::new(store)));
        b.set_idem(idem.clone());
        let trade = PgTrade::new(
            pg.reads().clone(),
            deps.ledger.clone(),
            idem,
            deps.clock.clone(),
        );
        let view = PgTradeView::new(pg.reads().clone());
        b.set_trade_reader(Arc::new(PgTradeReader(
            trade.clone(),
            view,
            pg.reads().clone(),
        )));
        b.set_trade_events(Arc::new(OpenTradeEvents(b.shutdown())));
        b.set_trade_service(Arc::new(PgTradeService::new(trade)));
    }
    #[cfg(not(feature = "postgres"))]
    let _ = deps;
}

/// The api `TradeReader` over `PgTrade::get`, with the stock fields from `PgTradeView` (CR-152)
/// and the derived `reallot_state` on the pool (CR-189).
#[cfg(feature = "postgres")]
struct PgTradeReader(PgTrade, PgTradeView, PgPool);

#[cfg(feature = "postgres")]
impl PgTradeReader {
    /// `PgTrade::get` with `reallot_state` by the M12 rule at the trade's version.
    // The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
    #[allow(clippy::result_large_err)]
    async fn trade(&self, id: TradeId) -> Result<Trade, Error> {
        let mut trade = self.0.get(id).await?;
        trade.reallot_state = reallot_state(&self.2, trade.id, trade.version).await?;
        Ok(trade)
    }
}

#[cfg(feature = "postgres")]
impl TradeReader for PgTradeReader {
    fn get(&self, id: TradeId) -> Pin<Box<dyn Future<Output = Result<Trade, Error>> + Send + '_>> {
        Box::pin(self.trade(id))
    }

    fn get_view(
        &self,
        id: TradeId,
    ) -> Pin<Box<dyn Future<Output = Result<TradeView, Error>> + Send + '_>> {
        Box::pin(async move {
            let trade = self.trade(id).await?;
            let view = self.1.get(id).await?;
            let allotted_bars = view
                .allotted_bars
                .into_iter()
                .map(|bar| AllottedBar {
                    bar_id: bar.bar_id,
                    bar_no: bar.bar_no,
                    weight: bar.weight,
                })
                .collect();
            Ok(TradeView {
                trade,
                stock: Some(TradeStock {
                    peti_count: view.peti_count,
                    allotted_bars,
                }),
            })
        })
    }
}

/// The api `TradeEvents` with no event source: an open stream that ends on app shutdown.
#[cfg(feature = "postgres")]
struct OpenTradeEvents(Shutdown);

#[cfg(feature = "postgres")]
impl TradeEvents for OpenTradeEvents {
    fn subscribe(
        &self,
        _id: TradeId,
        _after_seq: Option<i64>,
    ) -> Result<mpsc::Receiver<TradeEvent>, Error> {
        let (tx, rx) = mpsc::channel(1);
        let stop = self.0.clone();
        // Holds `tx` (and nothing else) until the body drops `rx` or shutdown starts.
        tokio::spawn(async move {
            tokio::select! {
                () = tx.closed() => {}
                () = stop.wait() => {}
            }
        });
        Ok(rx)
    }
}

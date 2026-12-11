//! `PgTradeService`: the M09 `TradeService` over the cores and the Postgres stores
//! (03-hld-modules §2 M09; paths/trades.yaml).

use async_trait::async_trait;
use toolaah_ports::{Error, Side, Trade, TradeCreate, TradePatch, TradeService, WriteCtx};
use toolaah_types::{Money, TradeId, Version};

use super::handle::PgTrade;
use crate::create::TradeCreator;
use crate::fix_cancel::FixCancel;
use crate::total_more::TotalMore;

/// `TradeService` on Postgres. Each call builds its stores with the call's `WriteCtx`.
#[derive(Clone)]
pub struct PgTradeService {
    h: PgTrade,
}

impl PgTradeService {
    /// Adapter over `h`.
    pub fn new(h: PgTrade) -> PgTradeService {
        PgTradeService { h }
    }
}

#[async_trait]
impl TradeService for PgTradeService {
    async fn create(&self, ctx: &WriteCtx, body: TradeCreate) -> Result<Trade, Error> {
        TradeCreator::new(self.h.create_store(ctx))
            .create(ctx, body)
            .await
    }

    async fn edit(
        &self,
        ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
        patch: TradePatch,
    ) -> Result<Trade, Error> {
        self.h
            .writer(ctx)
            .patch(id, expected, patch, "trade.edit")
            .await
    }

    async fn fix(
        &self,
        ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
        mcx_paise: Money,
    ) -> Result<Trade, Error> {
        FixCancel::new(self.h.fix_cancel_store(ctx))
            .fix(ctx, id, expected, mcx_paise)
            .await
    }

    async fn cancel(&self, ctx: &WriteCtx, id: TradeId, expected: Version) -> Result<Trade, Error> {
        FixCancel::new(self.h.fix_cancel_store(ctx))
            .cancel(ctx, id, expected)
            .await
    }

    async fn total(
        &self,
        ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
        peti: u32,
    ) -> Result<Trade, Error> {
        TotalMore::new(self.h.total_more_store(ctx))
            .total(ctx, id, expected, peti)
            .await
    }

    async fn more(&self, ctx: &WriteCtx, id: TradeId, peti: u32) -> Result<Trade, Error> {
        TotalMore::new(self.h.total_more_store(ctx))
            .more(ctx, id, peti)
            .await
    }

    async fn side_fix(
        &self,
        ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
        side: Side,
    ) -> Result<Trade, Error> {
        let mut patch = TradePatch::default();
        patch.side = Some(side);
        self.h
            .writer(ctx)
            .patch(id, expected, patch, "trade.side_fix")
            .await
    }
}

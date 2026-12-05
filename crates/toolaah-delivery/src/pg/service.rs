//! `PgDelivery`: the joint `impl DeliveryService`, delegating to `Handover` and `ExtraShort`.

use std::sync::Arc;

use async_trait::async_trait;
use toolaah_ports::{Clock, Db, DeliveryService, Error, IstDate, Ledger, UnitQty, WriteCtx};
use toolaah_types::{AllocationId, TradeId};

use super::handover::PgHandoverStore;
use crate::extra_short::carry_settle_ask_hook::CarrySettleAskHook;
use crate::extra_short::{ExtraShort, ExtraShortStore};
use crate::handover::Handover;

/// M18 `DeliveryService` over [`PgHandoverStore`] and a caller-supplied `ExtraShortStore`.
pub struct PgDelivery<E: ExtraShortStore> {
    handover: Handover<PgHandoverStore>,
    extra_short: ExtraShort<E>,
}

impl<E: ExtraShortStore> PgDelivery<E> {
    /// Builds both cores on the same `Db`; the handover store appends to `ledger` stamped by `clock`.
    pub fn new(
        db: Arc<dyn Db>,
        ledger: Arc<dyn Ledger>,
        clock: Arc<dyn Clock>,
        extra_short_store: E,
        ask_hook: Arc<dyn CarrySettleAskHook>,
    ) -> PgDelivery<E> {
        PgDelivery {
            handover: Handover::new(PgHandoverStore::new(ledger, clock), Arc::clone(&db)),
            extra_short: ExtraShort::new(extra_short_store, db, ask_hook),
        }
    }
}

#[async_trait]
impl<E: ExtraShortStore> DeliveryService for PgDelivery<E> {
    async fn handover(
        &self,
        ctx: &WriteCtx,
        allocations: Vec<AllocationId>,
        delivery_date: IstDate,
    ) -> Result<(), Error> {
        self.handover
            .handover(ctx, allocations, delivery_date)
            .await
    }

    async fn extra_short(
        &self,
        ctx: &WriteCtx,
        trade_id: TradeId,
        delivered: UnitQty,
        is_final: bool,
    ) -> Result<(), Error> {
        self.extra_short
            .extra_short(ctx, trade_id, delivered, is_final)
            .await
    }
}

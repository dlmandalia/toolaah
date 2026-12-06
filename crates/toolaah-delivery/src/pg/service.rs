//! `PgDelivery`: the joint `impl DeliveryService`, delegating to `Handover` and `ExtraShort`. With
//! the delivery-net flag on (`with_delivery_net(true, ..)`, off by default, CR-076), `handover` runs
//! `DeliveryNet::deliver` instead of `Handover`.

use std::sync::Arc;

use async_trait::async_trait;
use toolaah_ports::{
    Clock, Db, DeliveryService, Error, Idem, IstDate, Ledger, Settings, UnitQty, WriteCtx,
};
use toolaah_types::{AllocationId, TradeId};

use super::handover::PgHandoverStore;
use super::net_handover;
use crate::delivery_net::{DeliveryNet, NetFr55};
use crate::extra_short::carry_settle_ask_hook::CarrySettleAskHook;
use crate::extra_short::{ExtraShort, ExtraShortStore};
use crate::handover::Handover;

/// M18 `DeliveryService` over [`PgHandoverStore`] and a caller-supplied `ExtraShortStore`.
pub struct PgDelivery<E: ExtraShortStore> {
    handover: Handover<PgHandoverStore>,
    extra_short: ExtraShort<E>,
    db: Arc<dyn Db>,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
    /// The delivery-net flow; `None` is flag off.
    net: Option<DeliveryNet>,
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
            handover: Handover::new(
                PgHandoverStore::new(Arc::clone(&ledger), Arc::clone(&clock)),
                Arc::clone(&db),
            ),
            extra_short: ExtraShort::new(extra_short_store, Arc::clone(&db), ask_hook),
            db,
            ledger,
            clock,
            net: None,
        }
    }

    /// The delivery-net flag. `enabled` builds a `DeliveryNet` over the `Db` and `Ledger` given to
    /// [`PgDelivery::new`], and `handover` then runs it; `false` keeps the v053 path.
    pub fn with_delivery_net(
        self,
        enabled: bool,
        idem: Arc<dyn Idem>,
        settings: Arc<dyn Settings>,
        fr55: Arc<dyn NetFr55>,
    ) -> PgDelivery<E> {
        let net = enabled.then(|| {
            DeliveryNet::new(
                Arc::clone(&self.db),
                idem,
                Arc::clone(&self.ledger),
                settings,
                fr55,
            )
        });
        PgDelivery { net, ..self }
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
        match &self.net {
            None => {
                self.handover
                    .handover(ctx, allocations, delivery_date)
                    .await
            }
            Some(net) => {
                net_handover::handover(
                    net,
                    self.db.as_ref(),
                    self.clock.as_ref(),
                    ctx,
                    allocations,
                    delivery_date,
                )
                .await
            }
        }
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

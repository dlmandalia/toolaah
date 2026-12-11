//! `StockService` whose constructor runs no query: the inner `PgStockService` (and its commodity
//! map) is built on the first async call (CR-067; U2.00z "no query runs at wire time").

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};

use sqlx::PgPool;
use toolaah_ports::{
    Bar, BarIn, BarPatch, Clock, Db, Error, ErrorCode, Ledger, StockService, UnitQty, WriteCtx,
};
use toolaah_types::{BarId, CommodityId, ReceiptId, TradeId, Version};

use super::PgStockService;

/// Builds `PgStockService` on first use. A failed load goes back to that caller and is not kept,
/// so the next call loads again; when two first calls race, the first stored service wins.
pub struct LazyPgStockService {
    db: Arc<dyn Db>,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
    reads: PgPool,
    inner: Mutex<Option<Arc<PgStockService>>>,
}

impl LazyPgStockService {
    /// Keeps the parts only; runs no query and opens no connection.
    pub fn new(
        db: Arc<dyn Db>,
        ledger: Arc<dyn Ledger>,
        clock: Arc<dyn Clock>,
        reads: PgPool,
    ) -> LazyPgStockService {
        LazyPgStockService {
            db,
            ledger,
            clock,
            reads,
            inner: Mutex::new(None),
        }
    }

    /// The loaded service, if a load has succeeded. The lock is never held across `.await`.
    fn loaded(&self) -> Option<Arc<PgStockService>> {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The loaded service, loading it now if no load has succeeded yet.
    async fn service(&self) -> Result<Arc<PgStockService>, Error> {
        if let Some(svc) = self.loaded() {
            return Ok(svc);
        }
        let svc = Arc::new(
            PgStockService::load(
                Arc::clone(&self.db),
                Arc::clone(&self.ledger),
                Arc::clone(&self.clock),
                self.reads.clone(),
            )
            .await?,
        );
        let mut slot = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(Arc::clone(slot.get_or_insert(svc)))
    }
}

// Written out as the `async_trait` expansion, as `impl StockService for PgStockService` is.
impl StockService for LazyPgStockService {
    fn receipt<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        trade_id: TradeId,
        bars: Vec<BarIn>,
    ) -> Pin<Box<dyn Future<Output = Result<ReceiptId, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { self.service().await?.receipt(ctx, trade_id, bars).await })
    }

    /// `BUSY` until a first async call has loaded the commodity map; this method cannot load it.
    fn tolerance(&self, commodity_id: CommodityId, weight: &UnitQty) -> Result<(), Error> {
        match self.loaded() {
            Some(svc) => svc.tolerance(commodity_id, weight),
            None => Err(Error::new(
                ErrorCode::Busy,
                "stock service not loaded yet; retry",
            )),
        }
    }

    fn dup_bar<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: BarId,
        bars: Vec<BarIn>,
    ) -> Pin<Box<dyn Future<Output = Result<(), Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move { self.service().await?.dup_bar(ctx, id, bars).await })
    }

    fn patch_bar<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: BarId,
        expected: Version,
        patch: BarPatch,
    ) -> Pin<Box<dyn Future<Output = Result<Bar, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async move {
            self.service()
                .await?
                .patch_bar(ctx, id, expected, patch)
                .await
        })
    }
}

//! In-memory `ReceiptStore` for the U1.18 receipt tests; no database.
// Results carry the fixed port `Error` (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use toolaah_ports::{Commodity, Error, ErrorCode, UnitQty, WriteCtx};
use toolaah_stock::receipt::{NewReceipt, ReceiptContext, ReceiptStore};
use toolaah_types::{CommodityId, Qty, ReceiptId, TradeId, Version};

/// Silver: base unit kg, tolerance 0.001 kg (sql/0001 `commodity`).
pub const AG: CommodityId = CommodityId::new(1);
/// Gold: base unit g, tolerance 1 g (sql/0001 `commodity`).
pub const AU: CommodityId = CommodityId::new(2);

#[derive(Default)]
struct Inner {
    commodities: Vec<Commodity>,
    context: Option<Result<ReceiptContext, Error>>,
    /// Declared weights the test sends with the next receipt's bars, matched by position.
    declared: Vec<UnitQty>,
    /// Trade ids passed to `context`, in call order.
    context_calls: Vec<TradeId>,
    save_error: Option<Error>,
    save_calls: usize,
    saved: Vec<NewReceipt>,
    /// Bar numbers known only from a counterparty DO; `is_received` never reads them.
    do_only: Vec<(CommodityId, String)>,
}

/// Records every `save` call; cloned handles share state.
#[derive(Clone, Default)]
pub struct FakeStore {
    inner: Arc<Mutex<Inner>>,
}

impl FakeStore {
    /// A store with Ag and Au at their seed tolerances.
    pub fn new() -> FakeStore {
        let store = FakeStore::default();
        store.add_commodity(AG, "kg", 10);
        store.add_commodity(AU, "g", 10_000);
        store
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn add_commodity(&self, id: CommodityId, base_unit: &str, tolerance_e4: i64) {
        let mut inner = self.lock();
        inner.commodities.retain(|c| c.id != id);
        inner.commodities.push(Commodity::new(
            id,
            base_unit,
            base_unit,
            base_unit,
            Qty::from_e4(tolerance_e4),
            true,
            Version::new(1),
        ));
    }

    /// Sets the buy trade context for the next receipt and the declared weights (in `unit`) the
    /// test sends with its bars.
    pub fn set_context(&self, commodity_id: CommodityId, unit: &str, declared: &[i64]) {
        let mut inner = self.lock();
        inner.context = Some(Ok(ReceiptContext {
            trade_id: TradeId::new(7),
            commodity_id,
            first_seq: 1,
        }));
        inner.declared = declared
            .iter()
            .map(|v| UnitQty::new(Qty::from_e4(*v), unit))
            .collect();
    }

    pub fn declared(&self) -> Vec<UnitQty> {
        self.lock().declared.clone()
    }

    pub fn context_calls(&self) -> Vec<TradeId> {
        self.lock().context_calls.clone()
    }

    pub fn set_context_result(&self, result: Result<ReceiptContext, Error>) {
        self.lock().context = Some(result);
    }

    pub fn fail_save(&self, err: Error) {
        self.lock().save_error = Some(err);
    }

    pub fn add_do_only(&self, commodity_id: CommodityId, bar_no: &str) {
        self.lock().do_only.push((commodity_id, bar_no.to_owned()));
    }

    pub fn save_calls(&self) -> usize {
        self.lock().save_calls
    }

    pub fn saved(&self) -> Vec<NewReceipt> {
        self.lock().saved.clone()
    }

    pub fn do_only_len(&self) -> usize {
        self.lock().do_only.len()
    }
}

impl ReceiptStore for FakeStore {
    fn commodity(&self, id: CommodityId) -> Option<Commodity> {
        self.lock().commodities.iter().find(|c| c.id == id).cloned()
    }

    async fn context(&self, _ctx: &WriteCtx, trade_id: TradeId) -> Result<ReceiptContext, Error> {
        let mut inner = self.lock();
        inner.context_calls.push(trade_id);
        inner
            .context
            .clone()
            .unwrap_or_else(|| Err(Error::new(ErrorCode::NotFound, "no buy trade")))
    }

    async fn save(&self, receipt: NewReceipt) -> Result<ReceiptId, Error> {
        let mut inner = self.lock();
        inner.save_calls += 1;
        if let Some(err) = inner.save_error.clone() {
            return Err(err);
        }
        inner.saved.push(receipt);
        Ok(ReceiptId::new(
            i64::try_from(inner.saved.len()).unwrap_or(i64::MAX),
        ))
    }

    async fn is_received(&self, commodity_id: CommodityId, bar_no: &str) -> Result<bool, Error> {
        Ok(self.lock().saved.iter().any(|r| {
            r.bars
                .iter()
                .any(|b| b.commodity_id == commodity_id && b.bar_no == bar_no)
        }))
    }
}

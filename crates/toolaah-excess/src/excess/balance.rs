//! FR-86 balance: the exact 4 dp sum of one legal company's entries for one commodity.

use toolaah_ports::Error;
use toolaah_types::{CommodityId, LegalEntityId, Qty};

use super::ledger::validation;
use super::store::ExcessEntry;

/// Sums `qty_delta` over the entries of `legal_entity_id` and `commodity_id`; overflow is `VALIDATION`.
pub fn balance(
    entries: &[ExcessEntry],
    legal_entity_id: LegalEntityId,
    commodity_id: CommodityId,
) -> Result<Qty, Error> {
    entries
        .iter()
        .filter(|e| e.legal_entity_id == legal_entity_id && e.commodity_id == commodity_id)
        .try_fold(Qty::from_e4(0), |sum, e| {
            sum.checked_add(e.qty_delta)
                .map_err(|_| validation("excess balance overflows", "qty_delta", "overflow"))
        })
}

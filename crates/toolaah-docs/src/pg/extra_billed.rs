//! `ExtraBilledStore` on the ledger port: the `EXTRA_BILLED` event goes through `Ledger::append` in
//! the caller's `Tx`.

use std::sync::Arc;

use toolaah_ports::{Error, Ledger, NewEvent, Tx};
use toolaah_types::EventSeq;

/// Appends through the ledger head CTE (`Ledger::append`); runs no SQL of its own and never locks,
/// reads or writes `trade`.
///
/// `src/invoice/` has no `mod.rs` on main (U2.52 not merged), so `ExtraBilledStore` is not
/// compiled and [`PgExtraBilledStore::append_event`] has the trait method's signature as an
/// inherent method until then (evidence/U2.00g/defects.md D-1).
pub struct PgExtraBilledStore {
    ledger: Arc<dyn Ledger>,
}

impl PgExtraBilledStore {
    /// Wraps the ledger port.
    pub fn new(ledger: Arc<dyn Ledger>) -> PgExtraBilledStore {
        PgExtraBilledStore { ledger }
    }

    /// `ExtraBilledStore::append_event`: exactly one `Ledger::append`, its result unchanged.
    pub async fn append_event(
        &self,
        tx: &mut Box<dyn Tx>,
        event: NewEvent,
    ) -> Result<EventSeq, Error> {
        self.ledger.append(tx, event).await
    }
}

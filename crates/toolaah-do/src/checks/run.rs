//! The read-only facts seam and `DoChecks`, the `DoService::checks` entry point (03-hld-modules §2 M16).

use std::future::Future;

use toolaah_ports::{DoCreate, DoWarning, Error};
use toolaah_types::{TradeId, VaultId};

use super::DoFacts;
use super::rules::{evaluate, validate};

/// Reads the facts the DO checks need. Read-only: it has no write method and the checks never
/// write. The production implementation belongs to the wave integrator (U2.06).
pub trait DoFactsLookup: Send + Sync {
    /// Facts for `trade_ids` delivered from `vault_id`.
    fn facts(
        &self,
        trade_ids: &[TradeId],
        vault_id: VaultId,
    ) -> impl Future<Output = Result<DoFacts, Error>> + Send;
}

/// DO code checks over a `DoFactsLookup` (FR-89..91). The single `impl DoService` that joins
/// checks, pack and approve belongs to the wave integrator.
pub struct DoChecks<L> {
    lookup: L,
}

impl<L: DoFactsLookup> DoChecks<L> {
    /// Checks over `lookup`.
    pub fn new(lookup: L) -> Self {
        DoChecks { lookup }
    }

    /// Same contract as `DoService::checks`: validates the request (no lookup on failure), asks
    /// the lookup once (its error is returned unchanged), then runs `evaluate`. The collector
    /// facts are the request's `authority_letter` and `collector`; whatever the lookup returned
    /// for them is discarded, so no collector comes from the database or history (CR-086).
    pub async fn checks(&self, body: &DoCreate) -> Result<Option<DoWarning>, Error> {
        validate(body)?;
        let mut facts = self.lookup.facts(&body.trade_ids, body.vault_id).await?;
        set_request_collectors(&mut facts, body);
        evaluate(body, &facts)
    }
}

/// Sets the collector facts from the request (CR-086): `expected_collector` to the body's
/// `authority_letter` and `presented_collector` to its `collector`, discarding whatever the lookup
/// returned. `DoChecks::checks` and `DoIssuer::pack` (CR-094) both call it before `evaluate`.
pub fn set_request_collectors(facts: &mut DoFacts, body: &DoCreate) {
    facts.expected_collector = body.authority_letter.clone();
    facts.presented_collector = body.collector.clone();
}

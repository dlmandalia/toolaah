//! `Handover`: the `DeliveryService::handover` flow over `Db` and `HandoverStore` (ADR-017).

use std::sync::Arc;

use toolaah_ports::{Db, Error, ErrorCode, FieldErr, IstDate, WriteCtx};
use toolaah_types::AllocationId;

use super::store::{AllocState, HandoverRow, HandoverStore, Release};

/// Handover core; the joint `impl DeliveryService` delegates `handover` to it.
pub struct Handover<S: HandoverStore> {
    store: S,
    db: Arc<dyn Db>,
}

impl<S: HandoverStore> Handover<S> {
    /// Builds the core over a store and the `Db` port.
    pub fn new(store: S, db: Arc<dyn Db>) -> Handover<S> {
        Handover { store, db }
    }

    /// Releases `allocations` with `delivery_date` = the physical handover date, all or nothing
    /// (FR-79, FR-80). Errors keep their code; an uncommitted transaction writes nothing.
    pub async fn handover(
        &self,
        ctx: &WriteCtx,
        allocations: Vec<AllocationId>,
        delivery_date: IstDate,
    ) -> Result<(), Error> {
        let ids = sorted_ids(&allocations)?;
        let mut tx = self.db.tx().await?;
        let rows = self.store.lock(&mut tx, &ids).await?;
        let releases = plan(&ids, rows, delivery_date)?;
        self.store.release(&mut tx, ctx, &releases).await?;
        tx.commit().await
    }
}

/// The ids ascending; `VALIDATION` on `allocations` when empty or repeated.
pub(crate) fn sorted_ids(allocations: &[AllocationId]) -> Result<Vec<AllocationId>, Error> {
    if allocations.is_empty() {
        return Err(invalid("required", "no allocations to hand over"));
    }
    let mut ids = Vec::with_capacity(allocations.len());
    ids.extend_from_slice(allocations);
    ids.sort_unstable();
    if ids.windows(2).any(|w| w.first() == w.last()) {
        return Err(invalid("unique", "allocation listed twice"));
    }
    Ok(ids)
}

/// One `Release` per id, ascending, after checking the locked rows against `ids`.
fn plan(
    ids: &[AllocationId],
    mut rows: Vec<HandoverRow>,
    delivery_date: IstDate,
) -> Result<Vec<Release>, Error> {
    rows.sort_unstable_by_key(|r| r.id);
    if rows
        .windows(2)
        .any(|w| w.first().map(|r| r.id) == w.last().map(|r| r.id))
    {
        return Err(Error::new(
            ErrorCode::Internal,
            "store locked one allocation twice",
        ));
    }
    if rows.iter().any(|r| ids.binary_search(&r.id).is_err()) {
        return Err(Error::new(
            ErrorCode::Internal,
            "store locked an allocation not asked for",
        ));
    }
    let mut releases = Vec::with_capacity(ids.len());
    for id in ids {
        let row = rows
            .binary_search_by_key(id, |r| r.id)
            .ok()
            .and_then(|i| rows.get(i))
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "allocation not found"))?;
        match row.state {
            AllocState::Committed | AllocState::Billed => {}
            AllocState::Preview | AllocState::Reversed => {
                return Err(invalid("state", "allocation is not booked"));
            }
            AllocState::Released | AllocState::Received => {
                return Err(Error::new(
                    ErrorCode::ReleasedLocked,
                    "allocation already handed over",
                ));
            }
        }
        releases.push(Release {
            id: row.id,
            delivery_date,
            expected_version: row.version,
        });
    }
    Ok(releases)
}

fn invalid(rule: &'static str, detail: &'static str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, detail);
    e.fields.push(FieldErr::new("allocations", rule));
    e
}

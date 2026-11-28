//! `ExcessLedgerService`: the `ExcessLedger` port over an `ExcessStore` (04-lld/01-budgets-core M13).
//! Every check runs before the one `insert`, so each `Err` leaves zero writes. It never begins or
//! commits a txn.

use async_trait::async_trait;
use toolaah_ports::{Error, ErrorCode, ExcessEntryIn, ExcessLedger, FieldErr, Tx};
use toolaah_types::{ExcessEntryId, Qty};

use super::store::ExcessStore;

/// M13 `ExcessLedger` over a store.
#[derive(Debug)]
pub struct ExcessLedgerService<S: ExcessStore> {
    store: S,
}

impl<S: ExcessStore> ExcessLedgerService<S> {
    /// Service over `store`.
    pub fn new(store: S) -> ExcessLedgerService<S> {
        ExcessLedgerService { store }
    }
}

#[async_trait]
impl<S: ExcessStore> ExcessLedger for ExcessLedgerService<S> {
    /// FR-86: appends `entry` unchanged; a zero `qty_delta` is `VALIDATION`.
    async fn post(
        &self,
        tx: &mut Box<dyn Tx>,
        entry: ExcessEntryIn,
    ) -> Result<ExcessEntryId, Error> {
        if entry.qty_delta.e4() == 0 {
            return Err(validation(
                "excess qty_delta is zero",
                "qty_delta",
                "non_zero",
            ));
        }
        self.store.insert(tx, entry, None).await
    }

    /// Appends the negation of entry `id`. A reversal, or an entry already reversed, is `VALIDATION`.
    async fn reverse(
        &self,
        tx: &mut Box<dyn Tx>,
        id: ExcessEntryId,
    ) -> Result<ExcessEntryId, Error> {
        let Some(original) = self.store.get(tx, id).await? else {
            return Err(Error::new(ErrorCode::NotFound, "excess entry not found"));
        };
        if original.reverses_id.is_some() {
            return Err(validation(
                "excess entry is a reversal",
                "id",
                "not_reversal",
            ));
        }
        if self.store.is_reversed(tx, id).await? {
            return Err(validation(
                "excess entry is already reversed",
                "id",
                "not_reversed",
            ));
        }
        let negated = Qty::from_e4(0)
            .checked_sub(original.qty_delta)
            .map_err(|_| validation("excess qty_delta overflows", "qty_delta", "overflow"))?;
        let entry = ExcessEntryIn::new(
            original.legal_entity_id,
            original.commodity_id,
            negated,
            original.alloc_id,
        );
        self.store.insert(tx, entry, Some(id)).await
    }
}

pub(super) fn validation(detail: &'static str, path: &'static str, rule: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, detail);
    err.fields.push(FieldErr::new(path, rule));
    err
}

//! Startup check (09-delta-v048-data.md §4): the invoice and note guards this unit relies on are
//! present and `pg_trigger.tgenabled = 'O'`.

use std::future::Future;

use toolaah_ports::Tx;

use super::error::{InvoiceError, StoreError};

/// T1, T2, T2c, T3, T4, T5, T5b (data.md §2; contracts/sql/0208_invoice_query_guards.sql).
pub const REQUIRED_TRIGGERS: [&str; 7] = [
    "trg_inv_transition",
    "trg_inv_current_parent",
    "trg_inv_no_cycle",
    "trg_inv_no_del",
    "trg_adjust_append",
    "trg_note_adjusted",
    "trg_note_adj_ref",
];

/// Reads `pg_trigger`.
pub trait TriggerCatalog: Sync {
    /// Runs [`super::sql::TRIGGERS`]: `(tgname, tgenabled)` for each of `names` that exists.
    fn triggers(
        &self,
        tx: &mut Box<dyn Tx>,
        names: &[&'static str],
    ) -> impl Future<Output = Result<Vec<(String, char)>, StoreError>> + Send;
}

/// Fails unless every [`REQUIRED_TRIGGERS`] entry is present with `tgenabled = 'O'`; the error
/// names every missing or disabled trigger.
pub async fn check_triggers<K: TriggerCatalog>(
    catalog: &K,
    tx: &mut Box<dyn Tx>,
) -> Result<(), InvoiceError> {
    let rows = catalog.triggers(tx, &REQUIRED_TRIGGERS).await?;
    let bad: Vec<String> = REQUIRED_TRIGGERS
        .iter()
        .filter_map(|name| match rows.iter().find(|(n, _)| n == name) {
            None => Some(format!("{name} missing")),
            Some((_, 'O')) => None,
            Some((_, state)) => Some(format!("{name} tgenabled='{state}'")),
        })
        .collect();
    if bad.is_empty() {
        Ok(())
    } else {
        Err(InvoiceError::Triggers(bad))
    }
}

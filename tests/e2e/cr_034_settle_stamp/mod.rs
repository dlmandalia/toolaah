//! CR-034 (issue #410, owner U1.41): holdout tests for the FR-159 settle-only
//! closed-short stamp hook `toolaah_delivery::extra_short::closed_short_stamp::
//! stamp_settle_closed_short` and its SQL constant (LLD `10-delta-v053-txn.md`
//! §2 step 3).
//!
//! Written by the holdout-writer role (ADR-009, ADR-024) from the issue and
//! the job spec only. The tests drive the hook through a hand-written `Tx`
//! double (no database, no mockall feature) and scan the product sources for
//! the wiring rules (settle only; never handover, initial short or carry).
//! The golden SQL text is `tests/golden/cr-034/settle_closed_short_stamp.sql`.

// The `Error` shape is fixed by 04-lld/00-error-codes §1, so result_large_err
// fires on the `Tx` double in `tests.rs`; allowed here so that file stays as
// written.
#[cfg(test)]
#[allow(clippy::result_large_err)]
mod tests;

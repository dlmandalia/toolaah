//! ORDER: 5
//! Wires the ledger. Owned by CR-211.
//!
//! Unit row: `Ledger` (M02). With the `postgres` feature and `Deps.pg` present, the slot is
//! `Deps.ledger` itself (the same `Arc` the services built from `Deps` hold). That is the real
//! `PgLedger`: in a `postgres` build with a `PgDb`, `Deps.ledger` comes only from
//! `deps_prod::prod_ledger`, which never fails there; the test stack's ledger double
//! (`test_mode.rs`) is reachable only when `prod_ledger` fails, which is only without `postgres`.
//! In every other case the slot is left unset, so prod exits 4 naming `Ledger (unset)`.

use crate::state::{Deps, StateBuilder};

/// Sets the `Ledger` slot from `deps.ledger`; no I/O.
pub fn wire(b: &mut StateBuilder, deps: &Deps) {
    #[cfg(feature = "postgres")]
    if let Some(_pg) = &deps.pg {
        b.set_ledger(deps.ledger.clone());
    }
    #[cfg(not(feature = "postgres"))]
    let _ = (b, deps);
}

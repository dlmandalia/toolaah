//! The M18 handover transaction (04-lld/05-delta-v027-layout.md §2), scripted on the fake store
//! because `toolaah-notes` has no dependency on `toolaah-delivery` (U2.30 `cut_fence`; D-610).
//! Same steps as `cut_fence`: `trade FOR SHARE`, `allocation FOR UPDATE ORDER BY id`, recheck
//! `trade.version` + delivered qty + row state in the same statement (2005), then the handover's own
//! write under those locks. It never writes the trade row.
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use toolaah_ports::{Db, Error, ErrorCode};
use toolaah_types::{Qty, Version};

use crate::fake::{Alloc, FakeDb, TRADE, block_on};

/// What the handover read before its txn.
#[derive(Clone, Debug)]
pub struct Expect {
    pub version: Version,
    pub delivered: Qty,
    pub row: Alloc,
}

/// Hands over (releases) `expect.row` in its own txn; 2005 when the recheck finds a change.
pub fn handover(db: &FakeDb, expect: &Expect) -> Result<(), Error> {
    let store = &db.store;
    let mut tx = block_on(db.tx())?;
    store.trade_share(&mut tx, TRADE);
    let (version, delivered, rows) = store.allocations_lock_recheck(&mut tx, TRADE);
    if version != expect.version {
        return Err(locked(format!(
            "trade version {} is now {}",
            expect.version.get(),
            version.get()
        )));
    }
    if delivered != expect.delivered {
        return Err(locked(format!(
            "delivered {} is now {}",
            expect.delivered.e4(),
            delivered.e4()
        )));
    }
    match rows.iter().find(|r| r.id == expect.row.id) {
        Some(r) if r.state == expect.row.state => {}
        _ => return Err(locked(format!("allocation {} moved", expect.row.id))),
    }
    if store.allocation_release(&mut tx, expect.row.id) != 1 {
        return Err(locked(format!("allocation {} not released", expect.row.id)));
    }
    block_on(tx.commit())
}

fn locked(detail: String) -> Error {
    Error::new(ErrorCode::ReleasedLocked, format!("handover: {detail}"))
}

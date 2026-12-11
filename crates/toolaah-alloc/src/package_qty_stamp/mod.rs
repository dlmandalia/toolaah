//! U2.58 M12 peti vs gold from the stamped `allocation.package_qty` (04-lld/11-delta-v057-data.md
//! §1, r3; T058).
//!
//! Peti iff the allocation's stamped `package_qty` is not NULL; gold (no peti) iff it is NULL.
//! The rule: never read `commodity.package_qty` at render. A later Settings change to the
//! commodity must not flip an old message (M4), so [`PackageKind`] is built from the stamp only.
//! The stamp itself is written at commit by the CR-036 hook in `commit/**` and, for rows that
//! predate it, by step 3 of `contracts/sql/0211_allocation_package_qty.sql`.
//!
//! [`backfill_stamp`] and [`commodity_package_pair_ok`] mirror 0211 steps 3 and 1/4 so the rules
//! can be tested without a database; neither returns a [`PackageKind`].

use toolaah_types::Qty;

/// Peti or gold for one allocation, from its stamped `package_qty` only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageKind {
    /// A peti commodity; carries the stamped package size (1e-4 units).
    Peti(Qty),
    /// Gold or any other no-peti commodity: the stamp is NULL.
    Gold,
}

impl PackageKind {
    /// `Peti(q)` iff the stamp is `Some(q)`, `Gold` iff it is `None`.
    pub const fn from_stamp(stamp: Option<Qty>) -> PackageKind {
        match stamp {
            Some(q) => PackageKind::Peti(q),
            None => PackageKind::Gold,
        }
    }
}

/// 0211 step 3: an unstamped row takes the commodity's package; a stamped row keeps its value.
pub const fn backfill_stamp(stamp: Option<Qty>, commodity_package_qty: Option<Qty>) -> Option<Qty> {
    match stamp {
        Some(q) => Some(q),
        None => commodity_package_qty,
    }
}

/// 0211 steps 1 and 4: `(package_name IS NULL) = (package_qty IS NULL)` on a commodity row.
pub const fn commodity_package_pair_ok(
    package_name: Option<&str>,
    package_qty: Option<Qty>,
) -> bool {
    package_name.is_none() == package_qty.is_none()
}

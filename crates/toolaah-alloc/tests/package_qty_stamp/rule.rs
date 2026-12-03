//! Peti vs gold from the stamp only: r3 gold both-NULL and the legacy-row backfill (G7 5, G7 8).

use toolaah_alloc::package_qty_stamp::{PackageKind, backfill_stamp, commodity_package_pair_ok};

use crate::{PACKAGE_25KG, SILVER_SEED_PACKAGE};

#[test]
fn package_qty_stamp_gold_both_null() {
    assert!(commodity_package_pair_ok(None, None), "gold seed");
    assert!(
        commodity_package_pair_ok(Some("peti"), Some(SILVER_SEED_PACKAGE)),
        "silver seed"
    );
    assert_eq!(PackageKind::from_stamp(None), PackageKind::Gold);
}

#[test]
fn package_qty_stamp_legacy_silver_backfill_is_peti() {
    let stamp = backfill_stamp(None, Some(SILVER_SEED_PACKAGE));
    assert_eq!(stamp, Some(SILVER_SEED_PACKAGE));
    assert_eq!(
        PackageKind::from_stamp(stamp),
        PackageKind::Peti(SILVER_SEED_PACKAGE)
    );
}

#[test]
fn package_qty_stamp_legacy_gold_backfill_stays_gold() {
    let stamp = backfill_stamp(None, None);
    assert_eq!(stamp, None);
    assert_eq!(PackageKind::from_stamp(stamp), PackageKind::Gold);
}

#[test]
fn package_qty_stamp_backfill_keeps_existing_stamp() {
    assert_eq!(
        backfill_stamp(Some(PACKAGE_25KG), Some(SILVER_SEED_PACKAGE)),
        Some(PACKAGE_25KG)
    );
    assert_eq!(backfill_stamp(Some(PACKAGE_25KG), None), Some(PACKAGE_25KG));
}

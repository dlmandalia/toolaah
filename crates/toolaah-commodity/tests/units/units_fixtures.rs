//! Seed fixtures matching `contracts/sql/0001_unit_commodity.sql`, plus the FR-77 rate bases as data.

use toolaah_commodity::units::{CommodityUnits, RateBasis, UnitRow};
use toolaah_ports::{Commodity, UnitQty};
use toolaah_types::{CommodityId, Qty, UnitFactor, Version};

pub const SILVER: CommodityId = CommodityId::new(1);
pub const GOLD: CommodityId = CommodityId::new(2);

/// sql/0001 `unit` rows: `g` 10000, `kg` 10000000 (1e-4 g).
pub fn unit_rows() -> Vec<UnitRow> {
    vec![
        UnitRow::new("g", UnitFactor::new(10_000).unwrap()),
        UnitRow::new("kg", UnitFactor::new(10_000_000).unwrap()),
    ]
}

/// sql/0001 `commodity` rows with `gold` on `gold_base`.
pub fn commodity_rows(gold_base: &str) -> Vec<Commodity> {
    let mut silver = Commodity::new(
        SILVER,
        "silver",
        "Silver",
        "kg",
        Qty::from_e4(10),
        true,
        Version::INITIAL,
    );
    silver.display_dp = Some(4);
    silver.package_name = Some("peti".to_string());
    silver.package_qty = Some(Qty::from_e4(300_000));
    let gold = Commodity::new(
        GOLD,
        "gold",
        "Gold",
        gold_base,
        Qty::from_e4(10_000),
        true,
        Version::INITIAL,
    );
    vec![silver, gold]
}

/// FR-77: gold per 10 g, silver per 1 kg.
pub fn bases() -> Vec<RateBasis> {
    vec![
        RateBasis::new(GOLD, UnitQty::new(Qty::from_e4(100_000), "g")),
        RateBasis::new(SILVER, UnitQty::new(Qty::from_e4(10_000), "kg")),
    ]
}

pub fn seed() -> CommodityUnits {
    CommodityUnits::new(unit_rows(), commodity_rows("g"), bases()).unwrap()
}

pub fn g(e4: i64) -> UnitQty {
    UnitQty::new(Qty::from_e4(e4), "g")
}

pub fn kg(e4: i64) -> UnitQty {
    UnitQty::new(Qty::from_e4(e4), "kg")
}

/// Deterministic xorshift64 for property-style loops (no `proptest` in the crate manifest).
pub struct Gen(u64);

impl Gen {
    pub fn new(seed: u64) -> Gen {
        Gen(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    pub fn next_i64(&mut self) -> i64 {
        self.next_u64() as i64
    }
}

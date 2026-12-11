//! AT-FR-34-a, AT-FR-38-a, AT-FR-39-a, AT-FR-77-a, AT-FR-97-a (02-prd; 07-test-plan).

use std::path::Path;

use toolaah_commodity::units::{CommodityUnits, UnitInForce};
use toolaah_ports::{Commodity, ErrorCode, Units};
use toolaah_types::{CommodityId, Money, Qty, Version};

use crate::units_fixtures::{GOLD, Gen, SILVER, bases, commodity_rows, g, kg, seed, unit_rows};

/// Every `.rs` file under `dir`, recursively.
fn rs_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Integer tokens in `src` with `_` separators removed.
fn int_tokens(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev_ident = false;
    for ch in src.chars() {
        if ch.is_ascii_digit() || (ch == '_' && !cur.is_empty()) {
            if !prev_ident {
                cur.push(ch);
            }
        } else {
            if !cur.is_empty() {
                out.push(cur.replace('_', ""));
                cur.clear();
            }
            prev_ident = ch.is_alphanumeric() || ch == '_';
        }
    }
    if !cur.is_empty() {
        out.push(cur.replace('_', ""));
    }
    out
}

#[test]
fn at_fr_34_a() {
    let units = seed();
    assert_eq!(units.commodity(SILVER).unwrap().base_unit, "kg");
    assert_eq!(units.commodity(GOLD).unwrap().base_unit, "g");

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/units");
    let mut files = Vec::new();
    rs_files(&dir, &mut files);
    assert!(!files.is_empty(), "no source under {}", dir.display());
    for file in files {
        let src = std::fs::read_to_string(&file).unwrap();
        for lit in ["\"g\"", "\"kg\"", "\"gold\"", "\"silver\""] {
            assert!(!src.contains(lit), "{} has literal {lit}", file.display());
        }
        for tok in int_tokens(&src) {
            assert!(
                !["10000", "10000000", "100000"].contains(&tok.as_str()),
                "{} has unit/basis literal {tok}",
                file.display()
            );
        }
    }
}

#[test]
fn units_int_tokens_sees_separators() {
    assert_eq!(int_tokens("a 10_000 b"), vec!["10000"]);
    assert_eq!(int_tokens("1_0000_000;"), vec!["10000000"]);
    assert!(int_tokens("x10000 u8").is_empty());
}

#[test]
fn at_fr_38_a() {
    let before = seed();
    let q = g(5_000_000);
    assert_eq!(
        before.unit_in_force(GOLD).unwrap(),
        UnitInForce {
            commodity: GOLD,
            unit_code: "g".to_string()
        }
    );

    let after = CommodityUnits::new(unit_rows(), commodity_rows("kg"), bases()).unwrap();
    assert_eq!(q, g(5_000_000));
    assert_eq!(q.unit_code, "g");
    assert_eq!(after.convert(&q, "g").unwrap(), Qty::from_e4(5_000_000));
    assert_eq!(after.unit_in_force(GOLD).unwrap().unit_code, "kg");
    assert_eq!(before.unit_in_force(GOLD).unwrap().unit_code, "g");
}

#[test]
fn at_fr_39_a() {
    let units = seed();
    let half = units.convert(&kg(5_000), "g").unwrap();
    assert_eq!(half, Qty::from_e4(5_000_000));
    assert_eq!(
        Qty::from_e4(5_000_000).checked_add(half).unwrap(),
        Qty::from_e4(10_000_000)
    );
    assert_eq!(
        units.convert(&kg(10_005), "g").unwrap(),
        Qty::from_e4(10_005_000)
    );
    assert_eq!(
        units.convert(&g(1), "kg").unwrap_err().code,
        ErrorCode::Validation
    );

    let max = units.convert(&kg(i64::MAX), "g").unwrap_err();
    assert_eq!(max.code, ErrorCode::Validation);

    let mut rng = Gen::new(0x9E37_79B9_7F4A_7C15);
    for i in 0..20_000 {
        let v = match i {
            0 => i64::MIN,
            1 => i64::MAX,
            2 => 0,
            _ => rng.next_i64() >> (rng.next_u64() % 63),
        };
        if let Ok(k) = units.convert(&g(v), "kg") {
            assert_eq!(units.convert(&kg(k.e4()), "g").unwrap(), Qty::from_e4(v));
        }
        match units.convert(&kg(v), "g") {
            Ok(q) => assert_eq!(q.e4(), v * 1000),
            Err(e) => {
                assert_eq!(e.code, ErrorCode::Validation);
                assert!(v.checked_mul(1000).is_none(), "kg->g failed for {v}");
            }
        }
    }
}

#[test]
fn at_fr_77_a() {
    let units = seed();
    let gold = units
        .value_at_rate(GOLD, &g(1_000_000), Money::from_paise(7_000_000))
        .unwrap();
    assert_eq!(gold.numer(), 70_000_000);
    assert_eq!(gold.denom(), 1);

    let r = Money::from_paise(9_123_457);
    let silver = units.value_at_rate(SILVER, &kg(20_000), r).unwrap();
    assert_eq!(silver.numer(), 2 * 9_123_457);
    assert_eq!(silver.denom(), 1);

    // Quantity in another unit is converted to the basis unit first.
    let gold_kg = units
        .value_at_rate(GOLD, &kg(1_000), Money::from_paise(7_000_000))
        .unwrap();
    assert_eq!(gold_kg.numer(), 70_000_000);

    let no_basis = CommodityUnits::new(unit_rows(), commodity_rows("g"), Vec::new()).unwrap();
    assert_eq!(
        no_basis
            .value_at_rate(GOLD, &g(1_000_000), Money::from_paise(7_000_000))
            .unwrap_err()
            .code,
        ErrorCode::Validation
    );
}

#[test]
fn at_fr_97_a() {
    let units = seed();
    for c in commodity_rows("g") {
        assert_eq!(
            units.unit_in_force(c.id).unwrap(),
            UnitInForce {
                commodity: c.id,
                unit_code: c.base_unit.clone()
            }
        );
    }
    assert_eq!(
        units.unit_in_force(CommodityId::new(99)).unwrap_err().code,
        ErrorCode::NotFound
    );

    let mut rng = Gen::new(0x2545_F491_4F6C_DD1D);
    let codes = ["g", "kg"];
    for n in 0..64_i64 {
        let rows: Vec<Commodity> = (0..n)
            .map(|i| {
                let base = codes[(rng.next_u64() % 2) as usize];
                Commodity::new(
                    CommodityId::new(i + 1),
                    format!("c{i}"),
                    format!("C{i}"),
                    base,
                    Qty::from_e4(1),
                    true,
                    Version::INITIAL,
                )
            })
            .collect();
        let snap = CommodityUnits::new(unit_rows(), rows.clone(), Vec::new()).unwrap();
        for c in &rows {
            let got = snap.unit_in_force(c.id).unwrap();
            assert_eq!(got.commodity, c.id);
            assert_eq!(got.unit_code, c.base_unit);
        }
        assert_eq!(
            snap.unit_in_force(CommodityId::new(n + 1))
                .unwrap_err()
                .code,
            ErrorCode::NotFound
        );
    }
}

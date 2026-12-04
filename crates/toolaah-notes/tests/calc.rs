//! U2.25 M38 qty-cut settle calc: AT-FR-126-a/f, AT-FR-127-e/f, AT-FR-129-a and GC-16
//! (07a-test-plan-annex §1, §2; 04-lld/05-delta-v027-notes §3).

use toolaah_notes::calc::{Direction, NotesCalc, SettleCalc, SideRate, settle};
use toolaah_ports::{Calc, CalcErr, CalcInput, NoteKind};
use toolaah_types::{Money, Qty, TypesError};

/// One unit of qty (1 kg for silver) in 1e-4 units.
const UNIT: i64 = 10_000;

fn side(mcx: i64, prem: i64) -> SideRate {
    SideRate {
        mcx: Money::from_paise(mcx),
        prem: Money::from_paise(prem),
    }
}

fn kg(units: i64) -> Qty {
    Qty::from_e4(units * UNIT)
}

/// GC-16 sides: sell net 153752 = 150000 + 3752, buyback net 152739 = 152000 + 739 (rupees per kg).
fn gc16_sides() -> (SideRate, SideRate) {
    (side(15_000_000, 375_200), side(15_200_000, 73_900))
}

/// Independent FR-45 reference: |numer/denom| paise to whole rupees, .50 up, then the sign.
fn reference_rupee_paise(numer: i128, denom: i128) -> i128 {
    let mag = numer.abs();
    let step = denom * 100;
    let mut rupees = mag / step;
    if (mag % step) * 2 >= step {
        rupees += 1;
    }
    if numer < 0 {
        -rupees * 100
    } else {
        rupees * 100
    }
}

fn assert_gc16(out: &SettleCalc) {
    assert_eq!(out.qty, kg(35), "MCX leg qty=35");
    assert_eq!(out.sell_net, Money::from_paise(15_375_200));
    assert_eq!(out.buyback_net, Money::from_paise(15_273_900));
    assert_eq!(out.diff_per_unit, Money::from_paise(101_300));
    assert_eq!(out.amount, Money::from_paise(3_545_500));
    assert_eq!(out.direction, Direction::Receivable);
    assert_eq!(out.round_off(), (0, 1));
}

/// GC-16 (07a §2): qty-cut 35 kg, sell net 153752, buyback net 152739 -> Rs 35,455 receivable (DN), no GST/TDS.
#[test]
fn gc16_calc_35455_receivable() -> Result<(), TypesError> {
    let (sell, buyback) = gc16_sides();
    let out = settle(kg(35), sell, buyback)?;
    assert_gc16(&out);
    Ok(())
}

/// AT-FR-126-a: "GC-16: 35 x (153752-152739)=35,455 receivable after buyback prem confirmed;
/// MCX leg qty=35, P&L=35,455".
#[test]
fn at_fr_126_a() -> Result<(), TypesError> {
    let (sell, buyback) = gc16_sides();
    let out = settle(kg(35), sell, buyback)?;
    assert_gc16(&out);
    assert_eq!(out.exact.numer(), 3_545_500);
    assert_eq!(out.exact.denom(), 1);
    Ok(())
}

/// splitmix64: a fixed-seed generator so every run checks the same cases.
struct Gen(u64);

impl Gen {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform-ish value in `lo..=hi`.
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        let span = (hi - lo) as u64 + 1;
        lo + (self.next() % span) as i64
    }
}

/// AT-FR-126-f: "proptest: each net=its MCX+prem; amount=qty x (sell_net-buyback_net);
/// FR-45 .50 up once (10.50->11, -1000.50->-1001)".
#[test]
fn at_fr_126_f() -> Result<(), TypesError> {
    // Fixed cases from the AT line.
    let out = settle(kg(1), side(1_050, 0), side(0, 0))?;
    assert_eq!(out.amount, Money::from_paise(1_100), "10.50 -> 11");
    let out = settle(kg(1), side(0, 0), side(100_000, 50))?;
    assert_eq!(out.amount, Money::from_paise(-100_100), "-1000.50 -> -1001");

    // Property sweep, bounded so nothing overflows: qty up to 1000 units, rates up to
    // Rs 2 lakh per unit, premiums +/- Rs 10,000.
    let mut g = Gen(0x0195_2025_0126_000F);
    for case in 0..5_000 {
        let qty = Qty::from_e4(g.range(1, 1_000 * UNIT));
        let sell = side(g.range(0, 20_000_000), g.range(-1_000_000, 1_000_000));
        let buyback = side(g.range(0, 20_000_000), g.range(-1_000_000, 1_000_000));
        let out = settle(qty, sell, buyback)?;

        let sell_net = sell.mcx.paise() + sell.prem.paise();
        let buyback_net = buyback.mcx.paise() + buyback.prem.paise();
        assert_eq!(out.sell_net.paise(), sell_net, "case {case}: sell net");
        assert_eq!(
            out.buyback_net.paise(),
            buyback_net,
            "case {case}: buyback net"
        );
        assert_eq!(out.diff_per_unit.paise(), sell_net - buyback_net);
        assert_eq!(out.qty, qty);

        // exact == qty x diff / 10_000 as a rational (cross-multiplied).
        let (n, d) = (out.exact.numer(), out.exact.denom());
        assert!(d > 0, "case {case}: denom {d}");
        let product = i128::from(qty.e4()) * i128::from(sell_net - buyback_net);
        assert_eq!(n * i128::from(UNIT), product * d, "case {case}: exact");

        assert_eq!(
            i128::from(out.amount.paise()),
            reference_rupee_paise(n, d),
            "case {case}: amount"
        );
        assert_eq!(out.amount.paise() % 100, 0, "case {case}: whole rupees");

        let (ro_n, ro_d) = out.round_off();
        assert_eq!(ro_d, d);
        assert!(
            ro_n.abs() <= 50 * ro_d,
            "case {case}: round-off {ro_n}/{ro_d}"
        );

        let want = match out.amount.paise() {
            a if a > 0 => Direction::Receivable,
            a if a < 0 => Direction::Payable,
            _ => Direction::NoNote,
        };
        assert_eq!(out.direction, want, "case {case}: direction");
    }
    Ok(())
}

/// AT-FR-127-e: "FR-45 on CN/DN amounts: 10.49->10, 10.50->11, 10.51->11; full mid-step
/// precision; round-off shown".
#[test]
fn at_fr_127_e() -> Result<(), TypesError> {
    for (diff, amount, round_off) in [(1_049, 1_000, -49), (1_050, 1_100, 50), (1_051, 1_100, 49)] {
        let out = settle(kg(1), side(20_000 + diff, -20_000), side(0, 0))?;
        assert_eq!(out.diff_per_unit, Money::from_paise(diff));
        assert_eq!(out.amount, Money::from_paise(amount), "diff {diff}");
        assert_eq!(out.round_off(), (round_off, 1), "diff {diff}");
        assert_eq!(out.direction, Direction::Receivable);
    }

    // 0.5001 kg x Rs 20.99 = 1049.7099 paise: the fraction is kept, and the single final
    // rounding gives Rs 10 (rounding to paise first would give 1050 paise -> Rs 11).
    let out = settle(Qty::from_e4(5_001), side(2_099, 0), side(0, 0))?;
    assert_eq!(out.exact.numer(), 10_497_099);
    assert_eq!(out.exact.denom(), 10_000);
    assert!(out.exact.denom() > 1);
    assert_eq!(out.amount, Money::from_paise(1_000));
    assert_eq!(out.round_off(), (1_000 * 10_000 - 10_497_099, 10_000));
    Ok(())
}

/// AT-FR-127-f: "CONFIRMED (Lakshmana): -1000.50->-1001 (half away from 0) so a CN mirrors its invoice".
#[test]
fn at_fr_127_f() -> Result<(), TypesError> {
    let out = settle(kg(1), side(500_000, -50), side(600_000, 0))?;
    assert_eq!(out.diff_per_unit, Money::from_paise(-100_050));
    assert_eq!(out.amount, Money::from_paise(-100_100));
    assert_eq!(out.direction, Direction::Payable);
    assert_eq!(out.round_off(), (-50, 1));
    Ok(())
}

/// AT-FR-129-a: "FR-129 (B6): CN and DN of Rs 35,455 each: GST 0, TDS 0, no GST/TDS line; total=35,455".
#[test]
fn at_fr_129_a() -> Result<(), TypesError> {
    let (sell, buyback) = gc16_sides();
    let dn = settle(kg(35), sell, buyback)?;
    let cn = settle(kg(35), buyback, sell)?;
    assert_eq!(dn.direction, Direction::Receivable);
    assert_eq!(cn.direction, Direction::Payable);
    // The rounded amount is the whole total: there is no tax line to add.
    assert_eq!(dn.amount, Money::from_paise(3_545_500));
    assert_eq!(cn.amount, Money::from_paise(-3_545_500));
    assert_eq!(dn.amount.paise().abs(), cn.amount.paise().abs());

    // M38 must not depend on M08 (notes §1).
    let src = include_str!("../src/calc.rs");
    assert!(!src.contains(concat!("toolaah", "_tax")));
    Ok(())
}

/// diff = 0: settlement row, no note (notes §3).
#[test]
fn diff_zero_no_note() -> Result<(), TypesError> {
    let out = settle(kg(35), side(15_000_000, 100), side(14_999_900, 200))?;
    assert_eq!(out.sell_net, out.buyback_net);
    assert_eq!(out.diff_per_unit, Money::from_paise(0));
    assert_eq!(out.amount, Money::from_paise(0));
    assert_eq!(out.exact.numer(), 0);
    assert_eq!(out.direction, Direction::NoNote);
    assert_eq!(out.round_off(), (0, 1));
    Ok(())
}

/// A non-zero diff that rounds to Rs 0 carries no money, so no note (spec assumption).
#[test]
fn rounds_to_zero_no_note() -> Result<(), TypesError> {
    let out = settle(Qty::from_e4(1), side(1, 0), side(0, 0))?;
    assert_eq!(out.diff_per_unit, Money::from_paise(1));
    assert_eq!(out.amount, Money::from_paise(0));
    assert_eq!(out.direction, Direction::NoNote);
    Ok(())
}

/// CN .50 golden (notes §3): 0.5 kg x -Rs 21 = -Rs 10.50 -> -Rs 11, CN.
#[test]
fn cn_half_rupee_rounds_away_from_zero() -> Result<(), TypesError> {
    let out = settle(
        Qty::from_e4(5_000),
        side(1_000_000, 0),
        side(1_000_000, 2_100),
    )?;
    assert_eq!(out.diff_per_unit, Money::from_paise(-2_100));
    assert_eq!(out.exact.numer(), -1_050);
    assert_eq!(out.exact.denom(), 1);
    assert_eq!(out.amount, Money::from_paise(-1_100));
    assert_eq!(out.direction, Direction::Payable);
    Ok(())
}

/// Net, diff and value overflow return `Overflow`; nothing wraps or panics (notes §1).
#[test]
fn overflow_is_an_error() {
    assert_eq!(
        settle(kg(1), side(i64::MAX, 1), side(0, 0)),
        Err(TypesError::Overflow),
        "sell net"
    );
    assert_eq!(
        settle(kg(1), side(0, 0), side(i64::MAX, 1)),
        Err(TypesError::Overflow),
        "buyback net"
    );
    assert_eq!(
        settle(kg(1), side(i64::MAX, 0), side(-1, 0)),
        Err(TypesError::Overflow),
        "diff"
    );
    assert_eq!(
        settle(Qty::from_e4(i64::MAX), side(100_000, 0), side(0, 0)),
        Err(TypesError::Overflow),
        "qty x diff past i64 paise"
    );
    assert_eq!(side(i64::MAX, 1).net(), Err(TypesError::Overflow));
}

/// The `Calc` port delegates to `settle` (notes §1, §3; ADR-020 §7).
#[test]
fn calc_port_delegates_to_settle() {
    let input = CalcInput {
        qty: kg(35),
        sell_net: Money::from_paise(15_375_200),
        buyback_net: Money::from_paise(15_273_900),
    };
    let out = NotesCalc.settle(&input);
    assert_eq!(out.map(|o| o.diff_per_kg), Ok(Money::from_paise(101_300)));
    assert_eq!(out.map(|o| o.amount_rupee), Ok(35_455));
    assert_eq!(out.map(|o| o.kind), Ok(Some(NoteKind::Dn)));

    let swapped = CalcInput {
        sell_net: input.buyback_net,
        buyback_net: input.sell_net,
        ..input
    };
    let out = NotesCalc.settle(&swapped);
    assert_eq!(out.map(|o| o.amount_rupee), Ok(-35_455));
    assert_eq!(out.map(|o| o.kind), Ok(Some(NoteKind::Cn)));

    let flat = CalcInput {
        buyback_net: input.sell_net,
        ..input
    };
    assert_eq!(NotesCalc.settle(&flat).map(|o| o.kind), Ok(None));

    let big = CalcInput {
        qty: Qty::from_e4(i64::MAX),
        ..input
    };
    assert_eq!(NotesCalc.settle(&big), Err(CalcErr::Overflow));
}

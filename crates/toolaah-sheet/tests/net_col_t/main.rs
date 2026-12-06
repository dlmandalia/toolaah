//! U2.64 M27 col T tests (12-delta-v061-api.md §6, R-8, m6): the three CR-065 combined goldens,
//! the kg and rate formats, and every refusal.

use toolaah_sheet::net_col_t::{NetColT, NetColTKind, NetColTRefused, render_net_col_t};

const RATE: i64 = 15_300_000;

fn input(kind: NetColTKind) -> NetColT<'static> {
    NetColT {
        inv_no: Some("83"),
        petis: 2,
        kind,
        net_e4: match kind {
            NetColTKind::ExtraBilled => 2000,
            _ => -2000,
        },
        net_short_e4: match kind {
            NetColTKind::ExtraBilled => 0,
            _ => 2000,
        },
        rate_paise: match kind {
            NetColTKind::ShortCarryFwd => None,
            _ => Some(RATE),
        },
        display_dp: None,
    }
}

fn text(t: &NetColT<'_>) -> String {
    render_net_col_t(t).unwrap()
}

#[test]
fn net_col_t_cr065_goldens() {
    assert_eq!(
        text(&input(NetColTKind::ExtraBilled)),
        "inv 83 | 2 peti combined | net EXTRA 0.2 kg | billed @1,53,000"
    );
    assert_eq!(
        text(&input(NetColTKind::ShortPriceDiff)),
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | price diff @1,53,000"
    );
    assert_eq!(
        text(&input(NetColTKind::ShortCarryFwd)),
        "inv 83 | 2 peti combined | net SHORT 0.2 kg | carry fwd"
    );
}

#[test]
fn net_col_t_unlinked_is_inv_dash() {
    let mut t = input(NetColTKind::ShortCarryFwd);
    t.inv_no = None;
    assert_eq!(
        text(&t),
        "inv - | 2 peti combined | net SHORT 0.2 kg | carry fwd"
    );
}

#[test]
fn net_col_t_short_prints_net_short_e4() {
    // R-8: a carry after partial credit prints the remaining short, not the original net.
    let mut t = input(NetColTKind::ShortCarryFwd);
    t.net_e4 = -5000;
    t.net_short_e4 = 2000;
    assert!(text(&t).contains("net SHORT 0.2 kg"), "{}", text(&t));
    let mut t = input(NetColTKind::ShortPriceDiff);
    t.net_e4 = -5000;
    t.net_short_e4 = 1500;
    assert!(text(&t).contains("net SHORT 0.15 kg"), "{}", text(&t));
}

#[test]
fn net_col_t_kg_decimals() {
    let kg = |e4: i64, dp: Option<i16>| {
        let mut t = input(NetColTKind::ShortCarryFwd);
        t.net_short_e4 = e4;
        t.display_dp = dp;
        text(&t)
    };
    assert!(kg(2000, Some(3)).contains("net SHORT 0.200 kg"));
    assert!(
        kg(2500, Some(1)).contains("net SHORT 0.25 kg"),
        "never rounded"
    );
    assert!(kg(10_000, None).contains("net SHORT 1 kg"));
    assert!(kg(10_000, Some(2)).contains("net SHORT 1.00 kg"));
    assert!(kg(1, None).contains("net SHORT 0.0001 kg"));
    assert!(kg(302_500, None).contains("net SHORT 30.25 kg"));
    assert!(kg(999_999_999, Some(0)).contains("net SHORT 99999.9999 kg"));
    assert!(kg(1_000_000_000, None).contains("net SHORT 100000 kg"));
    assert!(
        kg(2000, Some(9)).contains("net SHORT 0.2000 kg"),
        "at most 4"
    );
    assert!(kg(2000, Some(-1)).contains("net SHORT 0.2 kg"));
}

#[test]
fn net_col_t_rate_paise_and_grouping() {
    let rate = |p: i64| {
        let mut t = input(NetColTKind::ExtraBilled);
        t.rate_paise = Some(p);
        text(&t)
    };
    assert!(rate(15_300_050).ends_with("billed @1,53,000.50"));
    assert!(rate(15_300_005).ends_with("billed @1,53,000.05"));
    assert!(rate(1_234_567_800).ends_with("billed @1,23,45,678"));
    assert!(rate(99_900).ends_with("billed @999"));
    assert!(rate(1).ends_with("billed @0.01"));
}

#[test]
fn net_col_t_inv_no_charset() {
    let mut t = input(NetColTKind::ShortCarryFwd);
    t.inv_no = Some("INV/2026-27_0083.A");
    assert!(text(&t).starts_with("inv INV/2026-27_0083.A | "));
    let long = "A".repeat(32);
    t.inv_no = Some(&long);
    assert!(render_net_col_t(&t).is_ok());
}

#[test]
fn net_col_t_refusals() {
    let too_long = "A".repeat(33);
    for bad in ["", "8 3", "83|1", "=1+1", "inv#1", too_long.as_str()] {
        let mut t = input(NetColTKind::ExtraBilled);
        t.inv_no = Some(bad);
        assert_eq!(render_net_col_t(&t), Err(NetColTRefused::InvNo), "{bad:?}");
    }
    for e4 in [0, -1, 1_000_000_001] {
        let mut t = input(NetColTKind::ExtraBilled);
        t.net_e4 = e4;
        assert_eq!(render_net_col_t(&t), Err(NetColTRefused::Kg), "extra {e4}");
        let mut t = input(NetColTKind::ShortCarryFwd);
        t.net_short_e4 = e4;
        assert_eq!(render_net_col_t(&t), Err(NetColTRefused::Kg), "short {e4}");
    }
    for kind in [NetColTKind::ExtraBilled, NetColTKind::ShortPriceDiff] {
        for rate in [None, Some(0), Some(-100)] {
            let mut t = input(kind);
            t.rate_paise = rate;
            assert_eq!(
                render_net_col_t(&t),
                Err(NetColTRefused::Rate),
                "{kind:?} {rate:?}"
            );
        }
    }
    let mut t = input(NetColTKind::ShortCarryFwd);
    t.petis = 0;
    assert_eq!(render_net_col_t(&t), Err(NetColTRefused::Petis));
}

#[test]
fn net_col_t_never_a_formula() {
    for kind in [
        NetColTKind::ExtraBilled,
        NetColTKind::ShortPriceDiff,
        NetColTKind::ShortCarryFwd,
    ] {
        let t = text(&input(kind));
        assert!(t.starts_with("inv "), "{t}");
    }
}

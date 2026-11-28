//! AT-FR-28-a with the GC-06 Usha figures (02-prd FR-28; 07-test-plan GC-06).

use toolaah_ports::ReconKind;

use crate::{flag, inv, run};

/// GC-06: the two Usha lines and the GST line, in paise.
const USHA_LINES: [i64; 3] = [493_413_619, 491_189_970, 29_538_108];
/// GC-06: the Usha invoice total, in paise.
const USHA_TOTAL: i64 = 1_014_141_700;

fn usha(lines: [i64; 3], total: i64) -> toolaah_recon::eod::EodRow {
    inv("INV-USHA", "Usha", &lines, total)
}

fn line1(delta: i64) -> [i64; 3] {
    let [a, b, c] = USHA_LINES;
    [a + delta, b, c]
}

#[test]
fn eod_at_fr_28_a() {
    let db = || vec![usha(USHA_LINES, USHA_TOTAL)];

    // Exactly Rs 1.00 either way, on a line or on the total: no flag.
    for (lines, total) in [
        (line1(100), USHA_TOTAL),
        (line1(-100), USHA_TOTAL),
        (USHA_LINES, USHA_TOTAL + 100),
        (USHA_LINES, USHA_TOTAL - 100),
    ] {
        let flags = run(vec![usha(lines, total)], db()).unwrap();
        assert_eq!(flags, vec![], "lines {lines:?} total {total}");
    }

    // Rs 1.01 on a line: one ValueDiff naming the line.
    let flags = run(vec![usha(line1(101), USHA_TOTAL)], db()).unwrap();
    assert_eq!(
        flags,
        vec![flag(
            ReconKind::ValueDiff,
            "invoice INV-USHA: value diff line 1 4934136.19 -> 4934137.20"
        )]
    );

    // Rs 1.01 on the total: one ValueDiff naming the total.
    let flags = run(vec![usha(USHA_LINES, USHA_TOTAL + 101)], db()).unwrap();
    assert_eq!(
        flags,
        vec![flag(
            ReconKind::ValueDiff,
            "invoice INV-USHA: value diff total 10141417.00 -> 10141418.01"
        )]
    );

    // PRD: missing + altered + extra + Rs 2 diff gives 4 flags, in R8 order.
    let prd_db = vec![
        usha(USHA_LINES, USHA_TOTAL),
        inv("INV-C", "Gita", &[100_000], 100_000),
        inv("INV-A", "Asha", &[50_000], 50_000),
        inv("INV-B", "Bina", &[70_000], 70_000),
    ];
    let prd_upload = vec![
        inv("INV-X", "Xena", &[10_000], 10_000),
        inv("INV-C", "Gita", &[100_200], 100_000),
        usha(USHA_LINES, USHA_TOTAL),
        inv("INV-B", "Bina Traders", &[70_000], 70_000),
    ];
    let flags = run(prd_upload, prd_db.clone()).unwrap();
    assert_eq!(
        flags,
        vec![
            flag(ReconKind::Missing, "invoice INV-A: missing from upload"),
            flag(ReconKind::Altered, "invoice INV-B: altered party"),
            flag(
                ReconKind::ValueDiff,
                "invoice INV-C: value diff line 1 1000.00 -> 1002.00"
            ),
            flag(ReconKind::Extra, "invoice INV-X: not in DB"),
        ]
    );

    // Rs 1: every difference at +-100 paise, nothing missing, altered or extra: no flags.
    let rs1_upload = vec![
        inv("INV-C", "Gita", &[100_100], 100_000),
        usha(line1(-100), USHA_TOTAL + 100),
        inv("INV-B", "Bina", &[70_000], 69_900),
        inv("INV-A", "Asha", &[49_900], 50_100),
    ];
    assert_eq!(run(rs1_upload, prd_db).unwrap(), vec![]);
}

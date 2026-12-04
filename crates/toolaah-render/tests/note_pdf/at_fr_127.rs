//! FR-127: the CN/DN PDF shows the 14 fields (AT-FR-127-a/b/c).

use toolaah_render::note_pdf::note_source;

use super::{LABELS, assert_labels, assert_no_tax, assert_pdf, golden_cn, golden_dn, row};

#[test]
fn at_fr_127_a() {
    let note = golden_dn();
    let source = note_source(&note);
    let values = [
        "04-12-2026",
        "DN",
        "Acme Bullion",
        "B-0042",
        "Square-off below booked rate",
        "35 kg",
        "Rs 1,53,752",
        "Rs 1,52,739",
        "Rs 1,013",
        "Rs 35,455",
        "Party pays us",
        "Square-off",
        "7",
        "ISSUED",
    ];
    for (label, value) in LABELS.iter().zip(values) {
        assert!(
            source.contains(&row(label, value)),
            "{label}: {value}\n{source}"
        );
    }
    assert!(source.contains("\"Debit Note\""), "{source}");
    assert!(!source.contains("Credit Note"), "{source}");
    assert_pdf(&note);
}

#[test]
fn at_fr_127_b() {
    let note = golden_cn();
    let source = note_source(&note);
    assert_labels(&source);
    assert!(source.contains(&row("Type", "CN")), "{source}");
    assert!(source.contains("\"Credit Note\""), "{source}");
    assert!(!source.contains("Debit Note"), "{source}");
    assert!(source.contains(&row("Note no.", "3-R1")), "{source}");
    assert!(source.contains(&row("Diff/kg", "Rs -1,013")), "{source}");
    assert!(source.contains(&row("Status", "SUPERSEDED")), "{source}");
    assert_pdf(&note);
}

#[test]
fn at_fr_127_c() {
    for note in [golden_cn(), golden_dn()] {
        let source = note_source(&note);
        assert_no_tax(&source);
        assert!(source.contains(&row("Amount", "Rs 35,455")), "{source}");
        assert!(source.contains(&row("Total", "Rs 35,455")), "{source}");
    }
}

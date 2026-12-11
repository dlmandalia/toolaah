//! U2.35 M15 `note_pdf` tests: the minimal CN/DN PDF (FR-127, FR-129 / B6;
//! AT-FR-127-a/b/c, AT-FR-129-a). They check the Typst source and that
//! `render` returns a PDF.

mod at_fr_127;
mod at_fr_129;

use toolaah_render::note_pdf::{NoteKind, NotePdf, NoteStatus, QtyUnit, note_source, render};
use toolaah_types::{Money, Qty};

/// The 14 FR-127 labels, in document order.
const LABELS: [&str; 14] = [
    "Date",
    "Type",
    "Party",
    "Booking serial",
    "Reason",
    "Qty",
    "Booked MCX",
    "Sq-off MCX",
    "Diff/kg",
    "Amount",
    "Direction",
    "Source",
    "Note no.",
    "Status",
];

/// Golden DN: 35 kg, booked 1,53,752, sq-off 1,52,739, diff/kg 1,013,
/// amount 35,455, note no. 7.
fn golden_dn() -> NotePdf {
    NotePdf {
        date: "04-12-2026".to_owned(),
        kind: NoteKind::Dn,
        party: "Acme Bullion".to_owned(),
        booking_serial: "B-0042".to_owned(),
        reason: "Square-off below booked rate".to_owned(),
        qty: Qty::from_e4(350_000),
        unit: QtyUnit::Kg,
        booked_mcx: Money::from_paise(15_375_200),
        sqoff_mcx: Money::from_paise(15_273_900),
        diff_per_kg: Money::from_paise(101_300),
        amount_rupee: 35_455,
        direction: "Party pays us".to_owned(),
        source: "Square-off".to_owned(),
        note_no: "7".to_owned(),
        status: NoteStatus::Issued,
    }
}

/// Golden CN: the DN mirrored, diff/kg -1,013, amount -35,455, note no. 3-R1.
fn golden_cn() -> NotePdf {
    NotePdf {
        kind: NoteKind::Cn,
        reason: "Square-off above booked rate".to_owned(),
        diff_per_kg: Money::from_paise(-101_300),
        amount_rupee: -35_455,
        direction: "We pay party".to_owned(),
        note_no: "3-R1".to_owned(),
        status: NoteStatus::Superseded,
        ..golden_dn()
    }
}

/// One labelled row as it appears in the source.
fn row(label: &str, value: &str) -> String {
    format!("\"{label}\", \"{value}\"")
}

/// A Typst string literal of `s` (escapes `\` and `"`).
fn literal(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn assert_pdf(note: &NotePdf) {
    let pdf = render(note).expect("render");
    assert!(pdf.starts_with(b"%PDF-"), "not a PDF");
}

fn assert_no_tax(source: &str) {
    let lower = source.to_lowercase();
    assert!(!lower.contains("gst"), "GST in source:\n{source}");
    assert!(!lower.contains("tds"), "TDS in source:\n{source}");
    assert!(!source.contains('%'), "tax rate in source:\n{source}");
}

fn assert_labels(source: &str) {
    for label in LABELS {
        assert!(
            source.contains(&format!("\"{label}\", ")),
            "missing label {label}:\n{source}"
        );
    }
}

#[test]
fn escaping_prints_markup_as_text() {
    let nasty = r#"#panic() *x* _y_ $z$ "q" \ [a]"#;
    let note = NotePdf {
        party: nasty.to_owned(),
        reason: nasty.to_owned(),
        ..golden_dn()
    };
    let source = note_source(&note);
    assert!(
        source.contains(&format!("\"Party\", {}", literal(nasty))),
        "party not a literal:\n{source}"
    );
    assert!(
        source.contains(&format!("\"Reason\", {}", literal(nasty))),
        "reason not a literal:\n{source}"
    );
    assert_pdf(&note);
}

#[test]
fn escaping_control_characters() {
    let note = NotePdf {
        party: "Line one\nLine two\r\tend".to_owned(),
        ..golden_dn()
    };
    let source = note_source(&note);
    assert!(
        source.contains(r#""Line one\nLine two\r\tend""#),
        "{source}"
    );
    assert_pdf(&note);
}

#[test]
fn note_source_is_deterministic() {
    for note in [golden_dn(), golden_cn()] {
        assert_eq!(note_source(&note), note_source(&note));
    }
}

#[test]
fn formatting_money_and_qty() {
    let source = note_source(&golden_dn());
    assert!(
        source.contains(&row("Booked MCX", "Rs 1,53,752")),
        "{source}"
    );
    assert!(
        source.contains(&row("Sq-off MCX", "Rs 1,52,739")),
        "{source}"
    );
    assert!(source.contains(&row("Diff/kg", "Rs 1,013")), "{source}");
    assert!(source.contains(&row("Qty", "35 kg")), "{source}");

    let cn = note_source(&golden_cn());
    assert!(cn.contains(&row("Diff/kg", "Rs -1,013")), "{cn}");
    assert!(cn.contains(&row("Amount", "Rs 35,455")), "{cn}");
    assert!(cn.contains(&row("Total", "Rs 35,455")), "{cn}");
}

#[test]
fn formatting_paise_grouping_and_grams() {
    let note = NotePdf {
        qty: Qty::from_e4(1_002_500),
        unit: QtyUnit::G,
        booked_mcx: Money::from_paise(12_345_678_905),
        sqoff_mcx: Money::from_paise(99_950),
        diff_per_kg: Money::from_paise(-5),
        amount_rupee: 10_000_000,
        ..golden_dn()
    };
    let source = note_source(&note);
    assert!(source.contains(&row("Qty", "100.25 g")), "{source}");
    assert!(
        source.contains(&row("Booked MCX", "Rs 12,34,56,789.05")),
        "{source}"
    );
    assert!(source.contains(&row("Sq-off MCX", "Rs 999.50")), "{source}");
    assert!(source.contains(&row("Diff/kg", "Rs -0.05")), "{source}");
    assert!(
        source.contains(&row("Amount", "Rs 1,00,00,000")),
        "{source}"
    );
    assert!(source.contains(&row("Total", "Rs 1,00,00,000")), "{source}");
}

#[test]
fn formatting_extremes_do_not_overflow() {
    let note = NotePdf {
        qty: Qty::from_e4(i64::MIN),
        booked_mcx: Money::from_paise(i64::MIN),
        amount_rupee: i64::MIN,
        ..golden_dn()
    };
    let source = note_source(&note);
    assert!(
        source.contains(&row("Amount", "Rs 92,23,37,20,36,85,47,75,808")),
        "{source}"
    );
    assert_pdf(&note);
}

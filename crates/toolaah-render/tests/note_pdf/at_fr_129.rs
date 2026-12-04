//! FR-129 / B6: no GST and no TDS on a CN/DN; total equals amount (AT-FR-129-a).

use toolaah_render::note_pdf::{NoteStatus, note_source};

use super::{assert_no_tax, assert_pdf, golden_cn, golden_dn, row};

#[test]
fn at_fr_129_a() {
    for note in [golden_cn(), golden_dn()] {
        let source = note_source(&note);
        assert_no_tax(&source);
        assert_eq!(source.matches("\"Total\", ").count(), 1, "{source}");
        assert!(source.contains(&row("Amount", "Rs 35,455")), "{source}");
        assert!(source.contains(&row("Total", "Rs 35,455")), "{source}");
        assert_pdf(&note);
    }
}

#[test]
fn at_fr_129_a_every_status() {
    for status in [
        NoteStatus::Issued,
        NoteStatus::Superseded,
        NoteStatus::Cancelled,
    ] {
        let label = match status {
            NoteStatus::Issued => "ISSUED",
            NoteStatus::Superseded => "SUPERSEDED",
            NoteStatus::Cancelled => "CANCELLED",
        };
        for note in [golden_cn(), golden_dn()] {
            let note = super::NotePdf { status, ..note };
            let source = note_source(&note);
            assert_no_tax(&source);
            assert!(source.contains(&row("Status", label)), "{source}");
        }
    }
}

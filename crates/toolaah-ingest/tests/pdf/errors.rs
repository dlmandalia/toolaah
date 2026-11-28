//! Every failure is a typed `IngestErr`, repeatable, and leaves the input untouched.

use toolaah_ingest::pdf::doc_extract;
use toolaah_ports::{DocExtract, IngestErr};

use crate::{PACKING_LIST, text_pdf};

const CAP: usize = 10 * 1024 * 1024;

/// Runs twice on a copy and checks both results match and the bytes are unchanged.
fn run(input: &[u8]) -> Result<DocExtract, IngestErr> {
    let copy = input.to_vec();
    let first = doc_extract(&copy);
    let second = doc_extract(&copy);
    assert_eq!(first, second, "same bytes, same result");
    assert_eq!(copy, input, "input bytes unchanged");
    first
}

/// `PACKING_LIST` with line `at` replaced.
fn with_line(at: usize, line: &'static str) -> Vec<u8> {
    let mut lines = PACKING_LIST;
    lines[at] = line;
    text_pdf(&lines)
}

#[test]
fn pdf_errors_typed_zero_writes() {
    assert_eq!(run(&vec![b'x'; CAP + 1]), Err(IngestErr::TooLarge));
    assert_eq!(run(&vec![b'x'; CAP]), Err(IngestErr::Corrupt));

    let good = text_pdf(&PACKING_LIST);
    let half = good.get(..good.len() / 2).unwrap_or_default();
    let garbage: Vec<u8> = (0u32..4096)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    assert_eq!(run(b""), Err(IngestErr::Corrupt));
    assert_eq!(run(&garbage), Err(IngestErr::Corrupt));
    assert_eq!(run(half), Err(IngestErr::Corrupt));

    let no_table = text_pdf(&["PACKING LIST", "Invoice No: GST/26-27/77", "Thank you"]);
    let duplicate = with_line(4, "0012 2.5");
    let zero = with_line(4, "0013 0.0");
    let negative = with_line(4, "0013 -2.5");
    let thousands = with_line(5, "0101 1,000.5");
    let mismatch = with_line(6, "Total 123.8216");
    let grams = with_line(2, "Bar No  Weight (g)");
    let no_rows = text_pdf(&["PACKING LIST", "Bar No  Weight (kg)", "Total 0"]);
    for (name, pdf) in [
        ("no table", &no_table),
        ("duplicate bar_no", &duplicate),
        ("zero weight", &zero),
        ("negative weight", &negative),
        ("thousands separator", &thousands),
        ("total mismatch", &mismatch),
        ("gram header", &grams),
        ("no rows", &no_rows),
    ] {
        assert_eq!(run(pdf), Err(IngestErr::Layout), "{name}");
    }

    assert!(
        run(&good).is_ok(),
        "control: the unchanged packing list reads"
    );
}

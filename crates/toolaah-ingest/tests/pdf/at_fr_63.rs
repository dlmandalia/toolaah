//! AT-FR-63-a: a text PDF is extracted exactly; a bad weight or no text sends it to the AI.

use toolaah_ingest::pdf::doc_extract;
use toolaah_ports::IngestErr;

use crate::{PACKING_LIST, no_text_pdf, packing_list_extract, text_pdf};

#[test]
fn pdf_at_fr_63_a_packing_list_exact() {
    let got = doc_extract(&text_pdf(&PACKING_LIST));
    assert_eq!(got, Ok(packing_list_extract()));
}

#[test]
fn pdf_at_fr_63_a_five_decimal_weight_is_layout() {
    let mut lines = PACKING_LIST;
    lines[3] = "0012 1.00051";
    assert_eq!(doc_extract(&text_pdf(&lines)), Err(IngestErr::Layout));
}

#[test]
fn pdf_at_fr_63_a_no_text_is_layout() {
    assert_eq!(doc_extract(&no_text_pdf()), Err(IngestErr::Layout));
}

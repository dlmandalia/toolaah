//! U1.71 M28 `pdf` tests: `doc_extract` over one-page PDFs built in code (AT-FR-63-a, FR-63).

mod at_fr_63;
mod errors;
mod port;
mod props;

use toolaah_ports::{DocExtract, ExtractBar};
use toolaah_types::Qty;

/// Lines of the AT-FR-63-a packing list (spec requirement 14 a).
pub const PACKING_LIST: [&str; 7] = [
    "PACKING LIST",
    "Invoice No: GST/26-27/77",
    "Bar No  Weight (kg)",
    "0012 1.0005",
    "0013 2.5",
    "0101 120.321",
    "Total 123.8215",
];

/// The `DocExtract` AT-FR-63-a expects from `PACKING_LIST`.
pub fn packing_list_extract() -> DocExtract {
    let mut want = DocExtract::default();
    want.doc_type = Some("packing_list".to_owned());
    want.invoice_no = Some("GST/26-27/77".to_owned());
    want.bars = vec![
        ExtractBar::new("0012", Qty::from_e4(10_005)),
        ExtractBar::new("0013", Qty::from_e4(25_000)),
        ExtractBar::new("0101", Qty::from_e4(1_203_210)),
    ];
    want
}

/// A one-page PDF 1.4 with Helvetica and one `Tj` per line.
pub fn text_pdf(lines: &[&str]) -> Vec<u8> {
    let mut content = String::from("BT\n/F1 12 Tf\n14 TL\n50 750 Td\n");
    for line in lines {
        content.push_str(&format!("({}) Tj\nT*\n", escape(line)));
    }
    content.push_str("ET\n");
    one_page_pdf(&content)
}

/// A valid one-page PDF whose content stream draws a line and has no text operators.
pub fn no_text_pdf() -> Vec<u8> {
    one_page_pdf("1 w\n50 700 m\n300 700 l\nS\n")
}

fn escape(line: &str) -> String {
    line.replace('\\', "\\\\")
        .replace('(', "\\(")
        .replace(')', "\\)")
}

/// Writes catalog, pages, page, font and content objects with a computed xref table.
fn one_page_pdf(content: &str) -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] \
         /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>"
            .to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
        format!(
            "<< /Length {} >>\nstream\n{content}endstream",
            content.len()
        ),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    out
}

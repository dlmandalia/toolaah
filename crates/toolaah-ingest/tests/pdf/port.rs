//! The pure reader backs the M28 `Ingest` port the way a `MockIngest` caller drives it.

use toolaah_ports::{AllotExtract, DocExtract, Ingest, IngestErr};

use crate::{PACKING_LIST, packing_list_extract, text_pdf};

/// Test-local port impl: PDF half only.
struct PdfIngest;

impl Ingest for PdfIngest {
    fn doc_extract(&self, file: &[u8]) -> Result<DocExtract, IngestErr> {
        toolaah_ingest::pdf::doc_extract(file)
    }

    fn allot_extract(&self, _file: &[u8]) -> Result<AllotExtract, IngestErr> {
        Err(IngestErr::Layout)
    }
}

#[test]
fn pdf_implements_port_against_mock() {
    let _: fn(&[u8]) -> Result<DocExtract, IngestErr> = toolaah_ingest::pdf::doc_extract;

    let port: &dyn Ingest = &PdfIngest;
    assert_eq!(
        port.doc_extract(&text_pdf(&PACKING_LIST)),
        Ok(packing_list_extract())
    );
    assert_eq!(port.doc_extract(b"not a pdf"), Err(IngestErr::Corrupt));
    assert_eq!(
        port.doc_extract(&text_pdf(&["Hello"])),
        Err(IngestErr::Layout)
    );
    assert_eq!(port.allot_extract(b""), Err(IngestErr::Layout));
}

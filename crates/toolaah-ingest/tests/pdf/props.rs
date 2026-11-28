//! Arbitrary bytes never panic out of `doc_extract`; any `Ok` has bars with positive weights.

use proptest::prelude::*;
use toolaah_ingest::pdf::doc_extract;
use toolaah_ports::{DocExtract, IngestErr};

fn check(got: &Result<DocExtract, IngestErr>) {
    if let Ok(doc) = got {
        assert!(!doc.bars.is_empty());
        assert!(doc.bars.iter().all(|bar| bar.weight.e4() > 0));
    }
}

proptest! {
    #[test]
    fn pdf_proptest_no_panic(bytes in prop::collection::vec(any::<u8>(), 0..=64 * 1024)) {
        check(&doc_extract(&bytes));
    }

    #[test]
    fn pdf_proptest_no_panic_pdf_header(tail in prop::collection::vec(any::<u8>(), 0..=64 * 1024)) {
        let mut bytes = b"%PDF-1.4\n".to_vec();
        bytes.extend_from_slice(&tail);
        check(&doc_extract(&bytes));
    }
}

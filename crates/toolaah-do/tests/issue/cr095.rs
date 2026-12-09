//! CR-095: `pack` replays the issued DO before reading the invoice number, and `{inv_no}` is the
//! value of the invoice number's trailing digits (leading zeros stripped, 1..=`i32::MAX`).

use toolaah_ports::{DocRef, ErrorCode};
use toolaah_types::{DocId, Version};

use crate::{FakeStore, Issuer, block_on, body, ctx, t, world};

/// A world with trade 1 on invoice `invoice`.
fn seeded(invoice: &str) -> (Issuer, FakeStore) {
    let (issuer, store, _) = world();
    store.trade(1, invoice);
    (issuer, store)
}

#[test]
fn cr095_replay_returns_the_issued_do_before_the_invoice_read() {
    let (issuer, store) = seeded("GST/26-27/77");
    let doc = DocRef::new(DocId::new(9), Version::new(2));
    store.lock().replay = Some(doc);
    let r = block_on(issuer.pack(&ctx(), body(vec![t(1)]))).unwrap();
    assert_eq!(r, doc);
    assert_eq!(store.calls(), ["open_pack", "facts", "replay"]);
    assert_eq!(store.writes(), 0);
    assert!(store.lock().docs.is_empty());
}

#[test]
fn cr095_no_replay_packs_as_before() {
    let (issuer, store) = seeded("GST/26-27/77");
    block_on(issuer.pack(&ctx(), body(vec![t(1)]))).unwrap();
    assert_eq!(store.calls().get(2), Some(&"replay"));
    assert_eq!(store.calls().last(), Some(&"insert"));
    assert_eq!(store.writes(), 1);
}

#[test]
fn cr095_inv_no_strips_leading_zeros_and_keeps_raw_snapshot() {
    let (issuer, store) = seeded("INV/0045");
    let r = block_on(issuer.pack(&ctx(), body(vec![t(1)]))).unwrap();
    let d = store.doc(r.id);
    assert_eq!((d.number.as_str(), d.base.as_str()), ("45", "45"));
    let snap = &d.versions[0].snapshot;
    assert!(snap.contains(r#""invoice_no":"INV/0045""#), "{snap}");

    let (issuer, store) = seeded("GST/26-27/00123");
    let r = block_on(issuer.pack(&ctx(), body(vec![t(1)]))).unwrap();
    let d = store.doc(r.id);
    assert_eq!((d.number.as_str(), d.base.as_str()), ("123", "123"));
}

#[test]
fn cr095_inv_no_without_a_do_number_is_validation_on_invoice_no() {
    for (invoice, detail) in [
        (
            "INV/123456789012",
            "invoice number's trailing digits do not fit a DO number",
        ),
        ("INV/0000", "invoice number's trailing digits are zero"),
        ("INV/ABC", "invoice number does not end in a digit"),
    ] {
        let (issuer, store) = seeded(invoice);
        let err = block_on(issuer.pack(&ctx(), body(vec![t(1)]))).unwrap_err();
        assert_eq!(err.code, ErrorCode::Validation, "{invoice}");
        assert_eq!(err.code.num(), 1001);
        assert_eq!(err.detail, detail, "{invoice}");
        let f: Vec<(&str, &str)> = err
            .fields
            .iter()
            .map(|f| (f.path.as_ref(), f.rule.as_ref()))
            .collect();
        assert_eq!(f, [("invoice.no", "invoice_no_digits")], "{invoice}");
        assert!(!store.calls().contains(&"insert"), "{invoice}");
        assert_eq!(store.writes(), 0, "{invoice}");
    }
}

#[test]
fn cr095_inv_no_at_i32_max_fits() {
    let (issuer, store) = seeded("INV/002147483647");
    let r = block_on(issuer.pack(&ctx(), body(vec![t(1)]))).unwrap();
    assert_eq!(store.doc(r.id).number, "2147483647");
    let (issuer, store) = seeded("INV/2147483648");
    let err = block_on(issuer.pack(&ctx(), body(vec![t(1)]))).unwrap_err();
    assert_eq!(err.code, ErrorCode::Validation);
    assert_eq!(store.writes(), 0);
}

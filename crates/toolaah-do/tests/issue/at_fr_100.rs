use toolaah_do::issue::{
    DEFAULT_DO_NUMBER_FORMAT, DO_NUMBER_DEFAULT_FORMAT_KEY, DO_NUMBER_FORMAT_KEY,
};

use crate::{block_on, body, ctx, t, world};

/// AT-FR-100-a: the DO number comes from the invoice number; a format change applies to new DOs.
#[test]
fn issue_at_fr_100_a_number_from_invoice_and_format() {
    assert_eq!(DO_NUMBER_FORMAT_KEY, "do.number.format");
    assert_eq!(DO_NUMBER_DEFAULT_FORMAT_KEY, "do.number.default_format");
    assert_eq!(DEFAULT_DO_NUMBER_FORMAT, "{inv_no}");

    let (issuer, store, settings) = world();
    store.trade(1, "GST/26-27/77");
    store.trade(2, "GST/26-27/78");
    store.trade(3, "GST/26-27/79");
    store.trade(4, "GST/26-27/80");

    let r77 = block_on(issuer.pack(&ctx(), body(vec![t(1)]))).unwrap();
    assert_eq!(store.doc(r77.id).number, "77");
    assert_eq!(
        settings.gets(),
        [DO_NUMBER_FORMAT_KEY, DO_NUMBER_DEFAULT_FORMAT_KEY]
    );

    settings.put(DO_NUMBER_FORMAT_KEY, "DO-{inv_no}");
    settings.lock().gets.clear();
    let r78 = block_on(issuer.pack(&ctx(), body(vec![t(2)]))).unwrap();
    assert_eq!(store.doc(r78.id).number, "DO-78");
    assert_eq!(store.doc(r77.id).number, "77");
    assert_eq!(settings.gets(), [DO_NUMBER_FORMAT_KEY]);

    settings.put(DO_NUMBER_FORMAT_KEY, "{inv}");
    let r79 = block_on(issuer.pack(&ctx(), body(vec![t(3)]))).unwrap();
    assert_eq!(store.doc(r79.id).number, "GST/26-27/79");

    settings.put(DO_NUMBER_FORMAT_KEY, "D/{inv_no}/{inv}");
    let r80 = block_on(issuer.pack(&ctx(), body(vec![t(4)]))).unwrap();
    assert_eq!(store.doc(r80.id).number, "D/80/GST/26-27/80");
}

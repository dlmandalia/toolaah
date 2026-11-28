use toolaah_do::issue::{DO_NUMBER_DEFAULT_FORMAT_KEY, DO_NUMBER_FORMAT_KEY};
use toolaah_ports::{DoCreate, DocState};

use crate::{FakeStore, VAULT, block_on, ctx, t, world};

const SNAP: &str = concat!(
    r#"{"kind":"DO","vault_id":5,"invoice_no":"GST/26-27/77","trades":["#,
    r#"{"trade_id":1,"rates":"rates-1-v1","formula":"formula-1-v1","tax_config":"tax-1-v1"},"#,
    r#"{"trade_id":2,"rates":"rates-2-v1","formula":"formula-2-v1","tax_config":"tax-2-v1"}]}"#
);

/// AT-FR-94-a: a later config change leaves the issued DO's terms the same.
#[test]
fn issue_at_fr_94_a_config_change_doc_same() {
    let (issuer, store, settings) = world();
    store.trade(1, "GST/26-27/77");
    store.trade(2, "GST/26-27/77");

    let r = block_on(issuer.pack(&ctx(), DoCreate::new(vec![t(1), t(2)], VAULT))).unwrap();
    let before = store.doc(r.id).versions[0].snapshot.clone();
    assert_eq!(before, SNAP);

    {
        let mut s = store.lock();
        s.terms.insert(t(1), FakeStore::terms(1, "v2"));
        s.terms.insert(t(2), FakeStore::terms(2, "v2"));
    }
    settings.put(DO_NUMBER_FORMAT_KEY, "X-{inv_no}");
    settings.put(DO_NUMBER_DEFAULT_FORMAT_KEY, "Y-{inv}");

    assert_eq!(store.doc(r.id).versions[0].snapshot, before);

    store.reset();
    settings.lock().gets.clear();
    let r2 = block_on(issuer.reissue(&ctx(), r.id, r.version)).unwrap();
    let doc = store.doc(r2.id);
    assert_eq!(doc.versions[1].snapshot, before);
    assert_eq!(doc.versions[1].state, DocState::Issued);
    assert_eq!(doc.versions[1].supersedes, Some(1));
    assert!(!store.calls().contains(&"trade_terms"));
    assert!(settings.gets().is_empty());

    // Same inputs, other trade order: byte-identical snapshot.
    let (a, a_store, _) = world();
    let (b, b_store, _) = world();
    for s in [&a_store, &b_store] {
        s.trade(1, "GST/26-27/77");
        s.trade(2, "GST/26-27/77");
    }
    let ra = block_on(a.pack(&ctx(), DoCreate::new(vec![t(1), t(2)], VAULT))).unwrap();
    let rb = block_on(b.pack(&ctx(), DoCreate::new(vec![t(2), t(1)], VAULT))).unwrap();
    assert_eq!(
        a_store.doc(ra.id).versions[0].snapshot,
        b_store.doc(rb.id).versions[0].snapshot
    );
    assert_eq!(b_store.doc(rb.id).versions[0].snapshot, SNAP);
}

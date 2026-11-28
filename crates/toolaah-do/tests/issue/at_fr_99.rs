use toolaah_do::issue::NumberState;
use toolaah_ports::{DoCreate, DocState, ErrorCode};
use toolaah_types::Version;

use crate::{VAULT, block_on, ctx, t, world};

/// AT-FR-99-a: edit DO 77 gives 77-R1, again 77-R2; 77 is never reused.
#[test]
fn issue_at_fr_99_a_edit_burns_suffix() {
    let (issuer, store, _) = world();
    store.trade(1, "GST/26-27/77");
    store.trade(2, "INV/77");
    store.trade(3, "GST/26-27/80");

    let r = block_on(issuer.pack(&ctx(), DoCreate::new(vec![t(1)], VAULT))).unwrap();
    assert_eq!(store.doc(r.id).number, "77");
    assert_eq!(store.number("77"), Some(NumberState::Issued));

    let r1 = block_on(issuer.reissue(&ctx(), r.id, r.version)).unwrap();
    assert_eq!(r1.id, r.id);
    assert_eq!(r1.version, Version::new(2));
    let doc = store.doc(r.id);
    assert_eq!(doc.number, "77-R1");
    assert_eq!(doc.revision, 1);
    assert_eq!(store.number("77"), Some(NumberState::Burned));
    assert_eq!(store.number("77-R1"), Some(NumberState::Issued));
    assert_eq!(doc.versions[0].state, DocState::Superseded);
    assert_eq!(doc.versions[1].state, DocState::Issued);

    let r2 = block_on(issuer.reissue(&ctx(), r.id, r1.version)).unwrap();
    assert_eq!(r2.version, Version::new(3));
    let doc = store.doc(r.id);
    assert_eq!(doc.number, "77-R2");
    assert_eq!(doc.base, "77");
    assert_eq!(store.number("77-R1"), Some(NumberState::Burned));
    assert_eq!(store.number("77-R2"), Some(NumberState::Issued));
    assert_eq!(doc.versions[1].state, DocState::Superseded);
    assert_eq!(doc.versions[2].state, DocState::Issued);
    assert_eq!(doc.versions[2].supersedes, Some(2));

    // A new DO whose base would be 77 again.
    store.reset();
    let err = block_on(issuer.pack(&ctx(), DoCreate::new(vec![t(2)], VAULT))).unwrap_err();
    assert_eq!(err.code, ErrorCode::SeriesConflict);
    assert_eq!(err.code.num(), 2007);
    assert_eq!(store.writes(), 0);

    // An edit whose new number is already burned.
    let r80 = block_on(issuer.pack(&ctx(), DoCreate::new(vec![t(3)], VAULT))).unwrap();
    assert_eq!(store.doc(r80.id).number, "80");
    store
        .lock()
        .numbers
        .insert("80-R1".to_string(), NumberState::Burned);
    store.reset();
    let err = block_on(issuer.reissue(&ctx(), r80.id, r80.version)).unwrap_err();
    assert_eq!(err.code.num(), 2007);
    assert_eq!(store.writes(), 0);
    assert_eq!(store.doc(r80.id).number, "80");
}

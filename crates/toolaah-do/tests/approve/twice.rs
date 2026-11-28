//! Approve once: an `ISSUED` or `SENT` DO returns its stored ref and records no second approver.

use toolaah_ports::{DocKind, DocRef, DocState, Source, WriteCtx};
use toolaah_types::{DocId, Version};

use crate::{World, block_on, draft, row, svc};

#[test]
fn approve_twice_returns_stored_ref_no_second_write() {
    let world = World::with(&[
        (1, row(DocKind::Do, DocState::Issued, 1, 4)),
        (2, row(DocKind::Do, DocState::Sent, 2, 9)),
    ]);
    let svc = svc(&world);
    let ctx = WriteCtx::new(Source::Wa, "+919800000002");

    let issued = block_on(svc.approve(&ctx, DocId::new(1))).unwrap();
    assert_eq!(issued, DocRef::new(DocId::new(1), Version::new(4)));
    let sent = block_on(svc.approve(&ctx, DocId::new(2))).unwrap();
    assert_eq!(sent, DocRef::new(DocId::new(2), Version::new(9)));
    world.assert_zero_writes();
    assert!(world.events().is_empty());
    assert_eq!(world.row(1).state, DocState::Issued);
    assert_eq!(world.row(2).state, DocState::Sent);

    // A draft approved once, then again by another member: the second call writes nothing.
    let world = World::with(&[(5, draft(1, 1))]);
    let svc = crate::svc(&world);
    let first = block_on(svc.approve(&WriteCtx::new(Source::Wa, "+919800000001"), DocId::new(5)));
    let again = block_on(svc.approve(&ctx, DocId::new(5)));
    assert_eq!(first, again);
    assert_eq!(world.count("mark"), 1);
    assert_eq!(world.count("append"), 1);
    assert_eq!(world.count("commit"), 1);
    assert_eq!(world.events()[0].actor, "+919800000001");
}

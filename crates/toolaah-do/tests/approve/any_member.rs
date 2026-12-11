//! FR-5: any group member, or a UI user, may approve; each event carries its own sender.

use toolaah_ports::{DocRef, DocState, Source, WriteCtx};
use toolaah_types::{DocId, Version};

use crate::{World, block_on, draft, svc};

#[test]
fn approve_any_member_two_numbers() {
    let world = World::with(&[(1, draft(1, 1)), (2, draft(2, 5)), (3, draft(1, 2))]);
    let svc = svc(&world);

    let a = WriteCtx::new(Source::Wa, "+919800000001");
    let b = WriteCtx::new(Source::Wa, "+919800000002");
    let ui = WriteCtx::new(Source::Ui, "ui");

    let r1 = block_on(svc.approve(&a, DocId::new(1))).unwrap();
    let r2 = block_on(svc.approve(&b, DocId::new(2))).unwrap();
    let r3 = block_on(svc.approve(&ui, DocId::new(3))).unwrap();
    assert_eq!(r1, DocRef::new(DocId::new(1), Version::new(2)));
    assert_eq!(r2, DocRef::new(DocId::new(2), Version::new(6)));
    assert_eq!(r3, DocRef::new(DocId::new(3), Version::new(3)));
    for id in 1..=3 {
        assert_eq!(world.row(id).state, DocState::Issued);
    }

    let events = world.events();
    let senders: Vec<(&str, &str, Source, Option<&str>)> = events
        .iter()
        .map(|e| {
            (
                e.object_id.as_str(),
                e.actor.as_str(),
                e.source,
                e.msg_id.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        senders,
        vec![
            ("1", "+919800000001", Source::Wa, None),
            ("2", "+919800000002", Source::Wa, None),
            ("3", "ui", Source::Ui, None),
        ]
    );
    assert_eq!(world.count("commit"), 3);
}

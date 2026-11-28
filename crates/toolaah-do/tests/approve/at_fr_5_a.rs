//! AT-FR-5-a: ask in the group with zero writes, then any member approves and the sender is audited.

use toolaah_ports::{AskKind, DocRef, DocState, Source, WriteCtx};
use toolaah_types::{DocId, Version};

use crate::{CHAT, NOW, World, block_on, draft, svc};

#[test]
fn approve_at_fr_5_a_ask_then_any_member_approves_sender_audited() {
    let world = World::with(&[(7, draft(1, 3))]);
    let svc = svc(&world);
    let id = DocId::new(7);

    let ask = block_on(svc.ask(id, CHAT)).unwrap();
    assert_eq!(ask.q_no, "Q-001");
    let opened = world.opened();
    assert_eq!(opened.len(), 1);
    assert_eq!(opened[0].kind, AskKind::Do);
    assert_eq!(opened[0].chat_jid, CHAT);
    assert_eq!(opened[0].payload, r#"{"doc_id":7,"ver":1}"#);
    assert_eq!(world.count("open"), 1);

    // Nothing is applied before the answer.
    world.assert_zero_writes();
    assert_eq!(world.row(7).state, DocState::Draft);
    assert_eq!(world.row(7).version, Version::new(3));
    assert!(world.events().is_empty());

    let mut ctx = WriteCtx::new(Source::Wa, "+919800000001");
    ctx.msg_id = Some("wamid.1".into());
    let got = block_on(svc.approve(&ctx, id)).unwrap();
    assert_eq!(got, DocRef::new(id, Version::new(4)));
    assert_eq!(world.row(7).state, DocState::Issued);
    assert_eq!(world.row(7).version, Version::new(4));

    let events = world.events();
    assert_eq!(events.len(), 1);
    let ev = &events[0];
    assert_eq!(ev.actor, "+919800000001");
    assert_eq!(ev.msg_id.as_deref(), Some("wamid.1"));
    assert_eq!(ev.source, Source::Wa);
    assert_eq!(ev.action, "do.approve");
    assert_eq!(ev.object_type, "doc");
    assert_eq!(ev.object_id, "7");
    assert_eq!(ev.version, Version::new(4));
    assert_eq!(ev.at, NOW);
    assert_eq!(ev.before.as_deref(), Some(r#"{"state":"DRAFT"}"#));
    assert_eq!(ev.after.as_deref(), Some(r#"{"state":"ISSUED"}"#));
    assert_eq!(world.count("mark"), 1);
    assert_eq!(world.count("append"), 1);
    assert_eq!(world.count("commit"), 1);
    // The ask is not reopened by approve.
    assert_eq!(world.count("open"), 1);
}

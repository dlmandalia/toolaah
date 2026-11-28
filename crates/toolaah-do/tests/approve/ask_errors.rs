//! Every `ask` failure is a typed `Error`; `ask` never marks, appends or commits.

use std::sync::Arc;

use toolaah_ports::{AskRef, DocKind, DocState, Error, ErrorCode};
use toolaah_types::DocId;

use crate::{CHAT, World, assert_code, block_on, row, svc};

const ID: i64 = 7;

fn ask(world: &Arc<World>, chat_jid: &str) -> Result<AskRef, Error> {
    block_on(svc(world).ask(DocId::new(ID), chat_jid))
}

#[test]
fn approve_ask_errors_typed_zero_writes() {
    // Empty and whitespace chat: refused with no other call.
    for chat in ["", "  "] {
        let world = World::with(&[(ID, row(DocKind::Do, DocState::Draft, 1, 1))]);
        assert_code(ask(&world, chat), ErrorCode::Validation);
        assert!(world.calls().is_empty(), "{:?}", world.calls());
    }

    // Unknown id, and a doc that is not a DO.
    for rows in [
        vec![],
        vec![(ID, row(DocKind::Allotment, DocState::Draft, 1, 1))],
    ] {
        let world = World::with(&rows);
        assert_code(ask(&world, CHAT), ErrorCode::NotFound);
        assert_eq!(world.calls(), vec!["tx", "read"]);
        world.assert_zero_writes();
    }

    // Only a draft can be asked about.
    for state in [DocState::Issued, DocState::Sent, DocState::Superseded] {
        let world = World::with(&[(ID, row(DocKind::Do, state, 1, 1))]);
        assert_code(ask(&world, CHAT), ErrorCode::BlockedDo);
        assert_eq!(world.calls(), vec!["tx", "read"]);
        world.assert_zero_writes();
    }

    // Db::tx and lock/read failures.
    let world = World::with(&[(ID, row(DocKind::Do, DocState::Draft, 1, 1))]);
    world.fail(|f| f.tx = Some(Error::new(ErrorCode::Internal, "db down")));
    assert_code(ask(&world, CHAT), ErrorCode::Internal);
    assert_eq!(world.calls(), vec!["tx"]);
    let world = World::with(&[(ID, row(DocKind::Do, DocState::Draft, 1, 1))]);
    world.fail(|f| f.read = Some(Error::new(ErrorCode::Internal, "read failed")));
    assert_code(ask(&world, CHAT), ErrorCode::Internal);
    assert_eq!(world.calls(), vec!["tx", "read"]);

    // Asks::open failure: returned unchanged, one open call.
    let world = World::with(&[(ID, row(DocKind::Do, DocState::Draft, 1, 1))]);
    world.fail(|f| f.open = Some(Error::new(ErrorCode::Internal, "ask failed")));
    let e = assert_code(ask(&world, CHAT), ErrorCode::Internal);
    assert_eq!(e.detail, "ask failed");
    assert_eq!(world.calls(), vec!["tx", "read", "open"]);
    assert_eq!(world.count("open"), 1);
    world.assert_zero_writes();
}

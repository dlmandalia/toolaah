//! Every `approve` failure is a typed `Error` with an existing code and no commit (04-lld/00-error-codes §1, §2).

use std::sync::Arc;

use toolaah_ports::{DocKind, DocState, Error, ErrorCode, Source, WriteCtx};
use toolaah_types::DocId;

use crate::{World, assert_code, block_on, draft, row, svc};

const ID: i64 = 7;

fn ctx(actor: &str) -> WriteCtx {
    WriteCtx::new(Source::Wa, actor)
}

fn approve(world: &Arc<World>, actor: &str) -> Result<toolaah_ports::DocRef, Error> {
    block_on(svc(world).approve(&ctx(actor), DocId::new(ID)))
}

fn err(code: ErrorCode, detail: &'static str) -> Error {
    Error::new(code, detail)
}

#[test]
fn approve_errors_typed_zero_writes() {
    // Empty and whitespace actor: refused before any tx.
    for actor in ["", "   \t"] {
        let world = World::with(&[(ID, draft(1, 1))]);
        assert_code(approve(&world, actor), ErrorCode::Validation);
        assert!(world.calls().is_empty(), "{:?}", world.calls());
    }

    // Unknown id.
    let world = World::with(&[]);
    assert_code(approve(&world, "+919800000001"), ErrorCode::NotFound);
    assert_eq!(world.calls(), vec!["tx", "read"]);
    world.assert_zero_writes();

    // A doc that is not a DO.
    let world = World::with(&[(ID, row(DocKind::Proforma, DocState::Draft, 1, 1))]);
    assert_code(approve(&world, "+919800000001"), ErrorCode::NotFound);
    world.assert_zero_writes();
    assert_eq!(world.row(ID).state, DocState::Draft);

    // A superseded DO is blocked.
    let world = World::with(&[(ID, row(DocKind::Do, DocState::Superseded, 1, 2))]);
    assert_code(approve(&world, "+919800000001"), ErrorCode::BlockedDo);
    world.assert_zero_writes();

    // Db::tx failure: no store call.
    let world = World::with(&[(ID, draft(1, 1))]);
    world.fail(|f| f.tx = Some(err(ErrorCode::Internal, "db down")));
    let e = assert_code(approve(&world, "+919800000001"), ErrorCode::Internal);
    assert_eq!(e.detail, "db down");
    assert_eq!(world.calls(), vec!["tx"]);

    // Lock/read failure: no mark, append or commit.
    let world = World::with(&[(ID, draft(1, 1))]);
    world.fail(|f| f.read = Some(err(ErrorCode::Internal, "read failed")));
    let e = assert_code(approve(&world, "+919800000001"), ErrorCode::Internal);
    assert_eq!(e.detail, "read failed");
    assert_eq!(world.calls(), vec!["tx", "read"]);

    // mark issued: series conflict, returned unchanged, no append.
    let world = World::with(&[(ID, draft(1, 1))]);
    world.fail(|f| f.mark = Some(err(ErrorCode::SeriesConflict, "series busy")));
    let e = assert_code(approve(&world, "+919800000001"), ErrorCode::SeriesConflict);
    assert_eq!(e.code.num(), 2007);
    assert_eq!(e.detail, "series busy");
    assert_eq!(world.calls(), vec!["tx", "read", "mark"]);
    assert_eq!(world.count("append"), 0);
    assert_eq!(world.count("commit"), 0);

    // mark issued: stale version, returned unchanged.
    let world = World::with(&[(ID, draft(1, 1))]);
    world.fail(|f| f.mark = Some(err(ErrorCode::VersionStale, "stale")));
    let e = assert_code(approve(&world, "+919800000001"), ErrorCode::VersionStale);
    assert_eq!(e.detail, "stale");
    assert_eq!(world.count("append"), 0);
    assert_eq!(world.count("commit"), 0);

    // Ledger::append failure: the tx is dropped, the mark rolls back with it.
    let world = World::with(&[(ID, draft(1, 1))]);
    world.fail(|f| f.append = Some(err(ErrorCode::Internal, "ledger failed")));
    let e = assert_code(approve(&world, "+919800000001"), ErrorCode::Internal);
    assert_eq!(e.detail, "ledger failed");
    assert_eq!(world.calls(), vec!["tx", "read", "mark", "append"]);
    assert_eq!(world.count("commit"), 0);
    assert!(world.events().is_empty());

    // Commit failure: returned unchanged, nothing committed, no retry.
    let world = World::with(&[(ID, draft(1, 1))]);
    world.fail(|f| f.commit = Some(err(ErrorCode::Internal, "commit failed")));
    let e = assert_code(approve(&world, "+919800000001"), ErrorCode::Internal);
    assert_eq!(e.detail, "commit failed");
    assert_eq!(
        world.calls(),
        vec!["tx", "read", "mark", "append", "commit_failed"]
    );
    assert_eq!(world.count("commit"), 0);
}

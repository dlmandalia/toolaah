//! AT-FR-5-a: zero writes before the answer; any member may answer; the sender is recorded (07-test-plan FR-5).

use toolaah_ports::{AskKind, AskOpen, Asks, ErrorCode, Source, WriteCtx};

use crate::{FakeStore, assert_err, block_on, core};

#[test]
fn open_answer_at_fr_5_a() {
    let store = FakeStore::new();
    let asks = core(store.clone());
    let open = AskOpen::new(AskKind::Do, "120363000000000001@g.us", r#"{"do":"DO-7"}"#);

    let ask = block_on(asks.open(open)).unwrap();
    assert_eq!(ask.q_no, "Q-001");
    assert_eq!(store.row(ask.id).state, "OPEN");
    assert_eq!(store.writes(), 1);

    // Before any answer: still one write, and the only row is the OPEN ask.
    assert_eq!(store.writes(), 1);
    let rows = store.rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, ask.id);
    assert_eq!(rows[0].state, "OPEN");
    assert_eq!(rows[0].answer, None);
    assert_eq!(rows[0].answered_by, None);

    // A member who is not the opener and has no role answers; it is accepted.
    let member = WriteCtx::new(Source::Wa, "+919800000002");
    block_on(asks.answer(&member, ask.id, r#"{"ok":true}"#.to_owned())).unwrap();
    let row = store.row(ask.id);
    assert_eq!(row.state, "ANSWERED");
    assert_eq!(row.answer.as_deref(), Some(r#"{"ok":true}"#));
    assert_eq!(row.answered_by.as_deref(), Some("+919800000002"));
    assert_eq!(store.writes(), 2);

    // First answer wins: a second member gets VALIDATION and nothing changes.
    let other = WriteCtx::new(Source::Wa, "+919800000003");
    let err = block_on(asks.answer(&other, ask.id, r#"{"ok":false}"#.to_owned())).unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some(("state", "not_open")));
    assert_eq!(store.row(ask.id), row);
    assert_eq!(store.writes(), 2);
}

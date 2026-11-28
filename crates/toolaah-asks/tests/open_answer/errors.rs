//! Every failure is a typed `Error` and makes zero row writes (04-lld/01-budgets-core M20; 00-error-codes §2).

use toolaah_ports::{AskKind, AskOpen, Asks, Error, ErrorCode, Source, WriteCtx};
use toolaah_types::AskId;

use crate::{FakeStore, Method, MockStore, assert_err, block_on, core};

const JID: &str = "120363000000000001@g.us";
const SECRET: &str = "SECRET-UNTRUSTED-TEXT";

/// A mock store on which no method may run.
fn store_untouched() -> MockStore {
    let mut store = MockStore::new();
    store.expect_next_q_seq().never();
    store.expect_insert_open().never();
    store.expect_answer_open().never();
    store
}

fn open_with(f: impl FnOnce(&mut AskOpen)) -> AskOpen {
    let mut open = AskOpen::new(AskKind::Do, JID, format!(r#"{{"s":"{SECRET}"}}"#));
    f(&mut open);
    open
}

/// Asserts the error text holds no copy of the untrusted input.
fn assert_no_echo(err: &Error, text: &str) {
    assert!(!err.detail.contains(text), "{err:?}");
    for f in &err.fields {
        assert!(!f.path.contains(text) && !f.rule.contains(text), "{err:?}");
    }
}

/// `open` that fails validation: no store call on the mock, no write on the fake.
fn open_invalid(open: AskOpen, path: &str, rule: &str) {
    let err = block_on(core(store_untouched()).open(open.clone())).unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some((path, rule)));
    assert_no_echo(&err, SECRET);
    if open.payload.len() > 16 {
        assert_no_echo(&err, &open.payload);
    }

    let fake = FakeStore::new();
    let err = block_on(core(fake.clone()).open(open)).unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some((path, rule)));
    assert_eq!(fake.writes(), 0);
    assert!(fake.rows().is_empty());
}

/// `answer` that fails validation: `answer_open` never runs and the OPEN row is unchanged.
fn answer_invalid(actor: &str, answer: String, path: &str, rule: &str) {
    let ctx = WriteCtx::new(Source::Wa, actor);
    let err =
        block_on(core(store_untouched()).answer(&ctx, AskId::new(1), answer.clone())).unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some((path, rule)));
    assert_no_echo(&err, SECRET);
    if answer.len() > 16 {
        assert_no_echo(&err, &answer);
    }

    let fake = FakeStore::new();
    let id = fake.seed("OPEN");
    let before = fake.row(id);
    let err = block_on(core(fake.clone()).answer(&ctx, id, answer)).unwrap_err();
    assert_err(&err, ErrorCode::Validation, Some((path, rule)));
    assert_eq!(fake.writes(), 0);
    assert_eq!(fake.row(id), before);
}

#[test]
fn open_answer_errors_typed_zero_writes() {
    let member = WriteCtx::new(Source::Wa, "+919800000002");

    // ---- open: validation, no store call ----
    open_invalid(
        open_with(|o| o.chat_jid = String::new()),
        "chat_jid",
        "empty",
    );
    open_invalid(
        open_with(|o| o.chat_jid = " \t".into()),
        "chat_jid",
        "empty",
    );
    open_invalid(open_with(|o| o.payload = String::new()), "payload", "empty");
    open_invalid(
        open_with(|o| o.payload = "  \n ".into()),
        "payload",
        "empty",
    );
    let mut big = format!(r#"{{"s":"{SECRET}","pad":""#);
    big.push_str(&"x".repeat(4097 - big.len() - 2));
    big.push_str(r#""}"#);
    assert_eq!(big.len(), 4097);
    open_invalid(open_with(|o| o.payload = big), "payload", "max_4kb");
    open_invalid(
        open_with(|o| o.claim_key = Some(String::new())),
        "claim_key",
        "empty",
    );
    open_invalid(
        open_with(|o| o.claim_key = Some("  ".into())),
        "claim_key",
        "empty",
    );

    // ---- open: next_q_seq fails with BUSY; insert_open never runs ----
    let mut store = MockStore::new();
    store
        .expect_next_q_seq()
        .times(1)
        .returning(|| Err(Error::new(ErrorCode::Busy, "series busy")));
    store.expect_insert_open().never();
    store.expect_answer_open().never();
    let err = block_on(core(store).open(open_with(|_| ()))).unwrap_err();
    assert_err(&err, ErrorCode::Busy, None);
    assert_eq!(err.detail, "series busy");
    let fake = FakeStore::new();
    fake.fail(Method::NextQSeq, Error::new(ErrorCode::Busy, "series busy"));
    let err = block_on(core(fake.clone()).open(open_with(|_| ()))).unwrap_err();
    assert_eq!(err, Error::new(ErrorCode::Busy, "series busy"));
    assert_eq!(fake.writes(), 0);

    // ---- open: next_q_seq returns 0; INTERNAL, insert_open never runs ----
    let mut store = MockStore::new();
    store.expect_next_q_seq().times(1).returning(|| Ok(0));
    store.expect_insert_open().never();
    store.expect_answer_open().never();
    let err = block_on(core(store).open(open_with(|_| ()))).unwrap_err();
    assert_err(&err, ErrorCode::Internal, None);

    // ---- open: insert_open fails with INTERNAL; passed through, no row ----
    let fake = FakeStore::new();
    fake.fail(
        Method::InsertOpen,
        Error::new(ErrorCode::Internal, "insert failed"),
    );
    let err = block_on(core(fake.clone()).open(open_with(|_| ()))).unwrap_err();
    assert_eq!(err, Error::new(ErrorCode::Internal, "insert failed"));
    assert_eq!(fake.writes(), 0);
    assert!(fake.rows().is_empty());

    // ---- answer: validation, answer_open never runs ----
    let answer = format!(r#"{{"s":"{SECRET}"}}"#);
    answer_invalid("", answer.clone(), "actor", "empty");
    answer_invalid("  \t", answer.clone(), "actor", "empty");
    answer_invalid("+919800000002", String::new(), "answer", "empty");
    answer_invalid("+919800000002", " \n".into(), "answer", "empty");
    let mut big = format!(r#"{{"s":"{SECRET}","pad":""#);
    big.push_str(&"y".repeat(4097 - big.len() - 2));
    big.push_str(r#""}"#);
    assert_eq!(big.len(), 4097);
    answer_invalid("+919800000002", big, "answer", "max_4kb");

    // ---- answer: unknown id; NOT_FOUND ----
    let fake = FakeStore::new();
    let id = fake.seed("OPEN");
    let before = fake.row(id);
    let err =
        block_on(core(fake.clone()).answer(&member, AskId::new(999), answer.clone())).unwrap_err();
    assert_err(&err, ErrorCode::NotFound, None);
    assert_no_echo(&err, SECRET);
    assert_eq!(fake.writes(), 0);
    assert_eq!(fake.row(id), before);

    // ---- answer: ANSWERED and EXPIRED asks; VALIDATION state/not_open, row unchanged ----
    for state in ["ANSWERED", "EXPIRED"] {
        let fake = FakeStore::new();
        let id = fake.seed(state);
        let before = fake.row(id);
        let err = block_on(core(fake.clone()).answer(&member, id, answer.clone())).unwrap_err();
        assert_err(&err, ErrorCode::Validation, Some(("state", "not_open")));
        assert_no_echo(&err, SECRET);
        assert_eq!(fake.writes(), 0);
        assert_eq!(fake.row(id), before);
    }

    // ---- answer: answer_open fails with DEADLINE; passed through, row still OPEN ----
    let fake = FakeStore::new();
    let id = fake.seed("OPEN");
    let before = fake.row(id);
    fake.fail(
        Method::AnswerOpen,
        Error::new(ErrorCode::Deadline, "store deadline"),
    );
    let err = block_on(core(fake.clone()).answer(&member, id, answer.clone())).unwrap_err();
    assert_eq!(err, Error::new(ErrorCode::Deadline, "store deadline"));
    assert_eq!(fake.writes(), 0);
    assert_eq!(fake.row(id), before);
    assert_eq!(fake.row(id).state, "OPEN");
}

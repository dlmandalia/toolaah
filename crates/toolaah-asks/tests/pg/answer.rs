//! `answer_open`: the three outcomes (8g), two concurrent answers (8h) and invalid answer (8i).

use toolaah_asks::open_answer::{AnswerOutcome, AskStore, NewAsk};
use toolaah_ports::{AskKind, ErrorCode};
use toolaah_types::AskId;

use crate::harness::{TestDb, test_db};

async fn open(db: &TestDb, q_no: &str) -> AskId {
    db.store()
        .insert_open(NewAsk {
            q_no: q_no.to_string(),
            kind: AskKind::Unit,
            chat_jid: "120363000000000001@g.us".to_string(),
            payload: r#"{"unit":"kg?"}"#.to_string(),
            claim_key: None,
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn t8g_answer_open_answers_an_open_row() {
    let Some(db) = test_db("ans_open").await else {
        return;
    };
    let id = open(&db, "Q-001").await;
    let got = db
        .store()
        .answer_open(id, r#"{"text":"kg"}"#, "919800000001")
        .await
        .unwrap();
    assert_eq!(got, AnswerOutcome::Answered);
    let row = db.ask(id.get()).await;
    assert_eq!(row.state, "ANSWERED");
    assert!(db.json_eq(id.get(), true, r#"{"text":"kg"}"#).await);
    assert_eq!(row.answered_by.as_deref(), Some("919800000001"));
    assert_eq!(row.version, 2);
    db.drop_schema().await;
}

#[tokio::test]
async fn t8g_answer_open_unknown_id_is_not_found() {
    let Some(db) = test_db("ans_unknown").await else {
        return;
    };
    let got = db
        .store()
        .answer_open(AskId::new(4242), r#"{"text":"kg"}"#, "919800000001")
        .await
        .unwrap();
    assert_eq!(got, AnswerOutcome::NotFound);
    assert_eq!(db.ask_count().await, 0);
    db.drop_schema().await;
}

#[tokio::test]
async fn t8g_answer_open_answered_or_expired_is_not_open_and_unchanged() {
    let Some(db) = test_db("ans_notopen").await else {
        return;
    };
    let store = db.store();
    let answered = open(&db, "Q-001").await;
    store
        .answer_open(answered, r#"{"text":"kg"}"#, "919800000001")
        .await
        .unwrap();
    let expired = open(&db, "Q-002").await;
    db.set_state(expired.get(), "EXPIRED").await;
    for id in [answered, expired] {
        let before = db.ask(id.get()).await;
        let got = store
            .answer_open(id, r#"{"text":"g"}"#, "919800000002")
            .await
            .unwrap();
        assert_eq!(got, AnswerOutcome::NotOpen);
        assert_eq!(db.ask(id.get()).await, before);
    }
    db.drop_schema().await;
}

#[tokio::test]
async fn t8h_two_concurrent_answers_exactly_one_wins() {
    let Some(db) = test_db("ans_race").await else {
        return;
    };
    let id = open(&db, "Q-001").await;
    let (a, b) = (db.store(), db.store());
    let ta = tokio::spawn(async move { a.answer_open(id, r#"{"who":"a"}"#, "a").await });
    let tb = tokio::spawn(async move { b.answer_open(id, r#"{"who":"b"}"#, "b").await });
    let ra = ta.await.unwrap().unwrap();
    let rb = tb.await.unwrap().unwrap();
    let winner = match (ra, rb) {
        (AnswerOutcome::Answered, AnswerOutcome::NotOpen) => "a",
        (AnswerOutcome::NotOpen, AnswerOutcome::Answered) => "b",
        other => panic!("expected one winner, got {other:?}"),
    };
    let row = db.ask(id.get()).await;
    assert_eq!(row.answered_by.as_deref(), Some(winner));
    assert!(
        db.json_eq(id.get(), true, &format!(r#"{{"who":"{winner}"}}"#))
            .await
    );
    assert_eq!(row.version, 2);
    db.drop_schema().await;
}

#[tokio::test]
async fn t8i_non_json_answer_is_validation_and_row_stays_open() {
    let Some(db) = test_db("ans_badjson").await else {
        return;
    };
    let id = open(&db, "Q-001").await;
    let before = db.ask(id.get()).await;
    let e = db
        .store()
        .answer_open(id, "kg {secret", "919800000001")
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert!(!e.detail.contains("secret"));
    let after = db.ask(id.get()).await;
    assert_eq!(after.state, "OPEN");
    assert_eq!(after, before);
    db.drop_schema().await;
}

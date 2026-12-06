//! `insert_open`: every `AskKind` round trip (8d), `q_no` clash (8e) and invalid payload (8f).

use toolaah_asks::open_answer::{AskStore, NewAsk};
use toolaah_ports::{AskKind, ErrorCode};

use crate::harness::test_db;

const KINDS: [(AskKind, &str); 8] = [
    (AskKind::Alias, "alias"),
    (AskKind::Merge, "merge"),
    (AskKind::Gst, "gst"),
    (AskKind::Unit, "unit"),
    (AskKind::Ambiguous, "ambiguous"),
    (AskKind::Do, "do"),
    (AskKind::File, "file"),
    (AskKind::Dup, "dup"),
];

fn new_ask(q_no: &str, kind: AskKind, payload: &str, claim_key: Option<&str>) -> NewAsk {
    NewAsk {
        q_no: q_no.to_string(),
        kind,
        chat_jid: "120363000000000001@g.us".to_string(),
        payload: payload.to_string(),
        claim_key: claim_key.map(str::to_string),
    }
}

#[tokio::test]
async fn t8d_insert_open_round_trips_every_kind() {
    let Some(db) = test_db("ins_kinds").await else {
        return;
    };
    let store = db.store();
    for (i, (kind, text)) in KINDS.iter().enumerate() {
        let q_no = format!("Q-{:03}", i + 1);
        let payload = format!(r#"{{"n": {i}, "text": "who is \"A\"?", "list": [1, 2]}}"#);
        let claim = (i % 2 == 0).then(|| format!("claim:{i}"));
        let id = store
            .insert_open(new_ask(&q_no, *kind, &payload, claim.as_deref()))
            .await
            .unwrap();
        let row = db.ask(id.get()).await;
        assert_eq!(row.kind, *text);
        assert_eq!(row.q_no, q_no);
        assert_eq!(row.chat_jid, "120363000000000001@g.us");
        assert!(db.json_eq(id.get(), false, &payload).await, "{text}");
        assert_eq!(row.claim_key, claim);
        assert_eq!(row.state, "OPEN");
        assert_eq!((row.answer, row.answered_by, row.version), (None, None, 1));
    }
    assert_eq!(db.ask_count().await, 8);
    db.drop_schema().await;
}

#[tokio::test]
async fn t8e_duplicate_q_no_is_series_conflict_and_writes_nothing() {
    let Some(db) = test_db("ins_dup").await else {
        return;
    };
    let store = db.store();
    store
        .insert_open(new_ask("Q-001", AskKind::Alias, "{}", None))
        .await
        .unwrap();
    let e = store
        .insert_open(new_ask(
            "Q-001",
            AskKind::Gst,
            r#"{"secret":"x"}"#,
            Some("k"),
        ))
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::SeriesConflict);
    assert!(!e.detail.contains("secret") && !e.detail.contains("Q-001"));
    assert_eq!(db.ask_count().await, 1);
    db.drop_schema().await;
}

#[tokio::test]
async fn t8f_non_json_payload_is_validation_and_writes_nothing() {
    let Some(db) = test_db("ins_badjson").await else {
        return;
    };
    let e = db
        .store()
        .insert_open(new_ask("Q-001", AskKind::Do, "not json {secret", None))
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert!(!e.detail.contains("secret"));
    assert_eq!(db.ask_count().await, 0);
    db.drop_schema().await;
}

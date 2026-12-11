//! `OpenAnswer<PgAskStore>` through the `toolaah_ports::Asks` trait (8j).

use toolaah_asks::open_answer::OpenAnswer;
use toolaah_ports::{AskKind, AskOpen, Asks, ErrorCode, FieldErr, Source, WriteCtx};

use crate::harness::test_db;

#[tokio::test]
async fn t8j_open_answer_over_pg_store_through_asks_port() {
    let Some(db) = test_db("port").await else {
        return;
    };
    let asks: Box<dyn Asks> = Box::new(OpenAnswer::new(db.store()));
    let r = asks
        .open(AskOpen::new(
            AskKind::Do,
            "120363000000000001@g.us",
            r#"{"trade_id":7}"#,
        ))
        .await
        .unwrap();
    assert_eq!(r.q_no, "Q-001");
    let row = db.ask(r.id.get()).await;
    assert_eq!((row.q_no.as_str(), row.state.as_str()), ("Q-001", "OPEN"));
    let ctx = WriteCtx::new(Source::Wa, "919800000001");
    asks.answer(&ctx, r.id, r#"{"text":"yes"}"#.to_string())
        .await
        .unwrap();
    assert_eq!(db.ask(r.id.get()).await.state, "ANSWERED");
    let e = asks
        .answer(&ctx, r.id, r#"{"text":"no"}"#.to_string())
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::Validation);
    assert_eq!(e.fields.as_slice(), [FieldErr::new("state", "not_open")]);
    db.drop_schema().await;
}

//! `OpenAnswer` fits the M20 `Asks` port and passes every field through to the store (03-hld-modules §2 M20).

use std::sync::Arc;

use mockall::Sequence;
use toolaah_asks::open_answer::{AnswerOutcome, format_q_no, kind_str};
use toolaah_ports::{AskKind, AskOpen, Asks, Source, WriteCtx};
use toolaah_types::AskId;

use crate::{FakeStore, MockStore, block_on, core};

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

#[test]
fn open_answer_implements_port_against_mock() {
    // Port fit, kinds, and fields kept: each open goes through `Arc<dyn Asks>` to one mocked insert.
    for (i, (kind, text)) in KINDS.into_iter().enumerate() {
        assert_eq!(kind_str(kind), Some(text));
        let claim = (i % 2 == 0).then(|| format!("claim-{text}"));
        let n = u64::try_from(i).unwrap() + 1;
        let expect_q = format_q_no(n);
        let expect_claim = claim.clone();
        let mut store = MockStore::new();
        store.expect_next_q_seq().times(1).returning(move || Ok(n));
        store
            .expect_insert_open()
            .times(1)
            .withf(move |a| {
                a.q_no == expect_q
                    && a.kind == kind
                    && kind_str(a.kind) == Some(text)
                    && a.chat_jid == "120363000000000001@g.us"
                    && a.payload == r#"{"k":"v"}"#
                    && a.claim_key == expect_claim
            })
            .returning(|_| Ok(AskId::new(41)));
        store.expect_answer_open().never();
        let asks: Arc<dyn Asks> = Arc::new(core(store));
        let mut open = AskOpen::new(kind, "120363000000000001@g.us", r#"{"k":"v"}"#);
        open.claim_key = claim;
        let ask = block_on(asks.open(open)).unwrap();
        assert_eq!(ask.id, AskId::new(41));
        assert_eq!(ask.q_no, format_q_no(n));
    }

    // Numbers: successive opens give distinct, increasing Q-nnn.
    let fake = FakeStore::new();
    let asks = core(fake.clone());
    let q: Vec<String> = (0..3)
        .map(|_| {
            block_on(asks.open(AskOpen::new(AskKind::Alias, "g@g.us", "{}")))
                .unwrap()
                .q_no
        })
        .collect();
    assert_eq!(q, ["Q-001", "Q-002", "Q-003"]);
    assert_eq!(format_q_no(1), "Q-001");
    assert_eq!(format_q_no(12), "Q-012");
    assert_eq!(format_q_no(999), "Q-999");
    assert_eq!(format_q_no(1000), "Q-1000");

    // Payload limit: exactly 4096 bytes is accepted.
    let big = "x".repeat(4096);
    let ask = block_on(asks.open(AskOpen::new(AskKind::File, "g@g.us", big.clone()))).unwrap();
    assert_eq!(fake.row(ask.id).ask.payload, big);

    // Answer call: exactly one `answer_open(id, answer, ctx.actor)`, from any source.
    let mut seq = Sequence::new();
    let mut store = MockStore::new();
    store.expect_next_q_seq().never();
    store.expect_insert_open().never();
    for (id, actor) in [(7, "+919800000002"), (8, "ui"), (9, "system")] {
        store
            .expect_answer_open()
            .times(1)
            .in_sequence(&mut seq)
            .withf(move |got, answer, by| {
                *got == AskId::new(id) && answer == r#"{"pick":2}"# && by == actor
            })
            .returning(|_, _, _| Ok(AnswerOutcome::Answered));
    }
    let asks: Arc<dyn Asks> = Arc::new(core(store));
    for (id, ctx) in [
        (7, WriteCtx::new(Source::Wa, "+919800000002")),
        (8, WriteCtx::new(Source::Ui, "ui")),
        (9, WriteCtx::new(Source::System, "system")),
    ] {
        block_on(asks.answer(&ctx, AskId::new(id), r#"{"pick":2}"#.to_owned())).unwrap();
    }
}

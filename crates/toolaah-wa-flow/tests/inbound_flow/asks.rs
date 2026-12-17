//! CR-176 tests: top-ups, bare numbers and the ask step (`InboundFlow::with_asks`) over a fake
//! `Asks` and a fake `AskLookup`.

use async_trait::async_trait;
use toolaah_ports::{AskKind, Asks};
use toolaah_wa_flow::inbound_flow::AskLookup;

use super::ai::AiSetup;
use super::*;

/// The `with_asks` inputs: how the lookup and `Asks::open` answer.
#[derive(Clone)]
pub(super) struct AskSetup {
    /// `Ok(Some(ask))` = an ask already has the claim key, `Ok(None)` = none, `Err` = that code.
    lookup: Result<Option<AskRef>, ErrorCode>,
    /// `Ok(())` = `Q-009` (id 9), `Err` = that code.
    open: Result<(), ErrorCode>,
}

impl AskSetup {
    fn ok() -> AskSetup {
        AskSetup {
            lookup: Ok(None),
            open: Ok(()),
        }
    }

    pub(super) fn ports(self, rec: &Arc<Mutex<Rec>>) -> (Arc<dyn Asks>, Arc<dyn AskLookup>) {
        let asks = Arc::new(FakeAsks {
            rec: Arc::clone(rec),
            open: self.open,
        });
        let lookup = Arc::new(FakeAskLookup {
            rec: Arc::clone(rec),
            lookup: self.lookup,
        });
        (asks, lookup)
    }
}

struct FakeAsks {
    rec: Arc<Mutex<Rec>>,
    open: Result<(), ErrorCode>,
}

#[async_trait]
impl Asks for FakeAsks {
    async fn open(&self, ask: AskOpen) -> Result<AskRef, Error> {
        lock(&self.rec).opens.push(ask);
        self.open
            .map(|()| AskRef::new(AskId::new(9), "Q-009"))
            .map_err(|c| Error::new(c, "fake open"))
    }

    async fn answer(&self, _ctx: &WriteCtx, _id: AskId, _answer: String) -> Result<(), Error> {
        Err(Error::new(ErrorCode::Internal, "not used"))
    }
}

struct FakeAskLookup {
    rec: Arc<Mutex<Rec>>,
    lookup: Result<Option<AskRef>, ErrorCode>,
}

impl AskLookup for FakeAskLookup {
    fn ask_for_claim<'a>(&'a self, claim_key: &'a str) -> LookupFuture<'a, Option<AskRef>> {
        lock(&self.rec).ask_lookups.push(claim_key.to_owned());
        let lookup = self.lookup.clone();
        Box::pin(async move { lookup.map_err(|c| Error::new(c, "fake lookup")) })
    }
}

/// A parsed `top_up` for `peti` in `mode` (`more` or `total`), replying to `reply_to`.
fn top_up(mode: &str, peti: u32, reply_to: Option<&str>) -> Intent {
    let mut intent = Intent::default();
    intent.kind = Some("top_up".to_owned());
    intent.total_mode = Some(mode.to_owned());
    intent.peti = Some(peti);
    intent.reply_to_msg_id = reply_to.map(str::to_owned);
    intent
}

/// The code parser reads the text as a bare number (FR-108).
fn bare() -> Setup {
    let mut setup = Setup::kind(None);
    setup.parse = Err(ParseErr::Ambiguous("mcx", "net"));
    setup
}

/// One message through a fresh flow; the ack and the record once its task has run.
async fn run(
    setup: Setup,
    intent: Option<Intent>,
    cut: Option<CutSetup>,
    ai: Option<AiSetup>,
    asks: Option<AskSetup>,
    m: WaInbound,
) -> (InboundAck, Arc<Mutex<Rec>>) {
    let h = build_all(setup, intent, cut, ai, asks);
    let ack = h.flow.inbound(m, 20, BUDGET).await;
    settle().await;
    (
        ack.map_err(|e| e.code).unwrap_or_else(|c| panic!("{c}")),
        h.rec,
    )
}

/// The `text` of a `WaReply` payload `{chat_jid, reply_to, text}`.
fn reply_text(payload: &str) -> &str {
    let (_, text) = payload
        .split_once("\"text\":\"")
        .unwrap_or_else(|| panic!("no text in {payload}"));
    text.strip_suffix("\"}")
        .unwrap_or_else(|| panic!("text is not last in {payload}"))
}

/// `(?i)(mcx.*net|net.*mcx)` without a regex crate.
fn mcx_or_net(text: &str) -> bool {
    let low = text.to_lowercase();
    let after = |a: &str, b: &str| low.find(a).is_some_and(|i| low[i + a.len()..].contains(b));
    after("mcx", "net") || after("net", "mcx")
}

/// One `WaReply` to `id` whose text starts with `q_no`, the claim closed once with 200, no note
/// and no 👍; the reply text.
fn one_question(rec: &Rec, id: &str, q_no: &str) -> String {
    assert_eq!(rec.enqueues.len(), 1, "{:?}", rec.enqueues);
    let (kind, payload) = &rec.enqueues[0];
    assert_eq!(*kind, OutboxKind::WaReply);
    assert!(
        payload.starts_with(&format!(
            "{{\"chat_jid\":\"{CHAT}\",\"reply_to\":\"{id}\",\"text\":"
        )),
        "{payload}"
    );
    let text = reply_text(payload).to_owned();
    assert!(text.starts_with(&format!("{q_no} ")), "{text}");
    assert_eq!(rec.finishes, finished(id, 200));
    assert_eq!(rec.commits, 1);
    assert!(rec.notes.is_empty(), "{:?}", rec.notes);
    no_react(rec);
    text
}

/// AC1: `N more` and `Total N` reach `apply` with eyes, as a quote or not, before the answer path.
#[tokio::test]
async fn cr176_top_up_reaches_apply_with_eyes() {
    for (mode, reply_to) in [
        ("more", Some("OPENER")),
        ("total", Some("OPENER")),
        ("total", None),
    ] {
        let (ack, rec) = run(
            Setup::kind(None),
            Some(top_up(mode, 10, reply_to)),
            Some(CutSetup::ok()),
            None,
            Some(AskSetup::ok()),
            wa("m-top", "10 more", SENDER, reply_to),
        )
        .await;
        assert_eq!(ack, InboundAck::Accepted { eyes: true }, "{mode}");
        let rec = lock(&rec);
        assert_eq!(rec.applies.len(), 1, "{mode}");
        let call = &rec.applies[0];
        assert_eq!(call.kind.as_deref(), Some("top_up"));
        assert_eq!(call.key, "m-top");
        assert_eq!(call.reply_to.as_deref(), reply_to);
        assert_eq!(call.react.emoji, "👍");
        assert!(rec.replies.is_empty(), "{mode}: not the answer path");
        assert!(rec.opens.is_empty() && rec.ask_lookups.is_empty());
        assert!(rec.enqueues.is_empty() && rec.finishes.is_empty());
    }
}

/// AC2: `149450` with no reply gets eyes, opens one `Ambiguous` ask keyed by the message id,
/// sends one "MCX or net?" question that starts with the `q_no`, applies nothing, closes 200.
#[tokio::test]
async fn cr176_bare_number_opens_one_ask() {
    let (ack, rec) = run(
        bare(),
        None,
        Some(CutSetup::ok()),
        Some(AiSetup::deal("trade")),
        Some(AskSetup::ok()),
        wa("m-bare", "149450", SENDER, None),
    )
    .await;
    assert_eq!(ack, InboundAck::Accepted { eyes: true });
    let rec = lock(&rec);
    assert_eq!(rec.ask_lookups, vec!["m-bare".to_owned()]);
    assert_eq!(rec.opens.len(), 1);
    let open = &rec.opens[0];
    assert_eq!(open.kind, AskKind::Ambiguous);
    assert_eq!(open.chat_jid, CHAT);
    assert_eq!(open.claim_key.as_deref(), Some("m-bare"));
    assert_eq!(
        open.payload,
        "{\"reason\":\"bare_number\",\"readings\":[\"mcx\",\"net\"]}"
    );
    let text = one_question(&rec, "m-bare", "Q-009");
    assert!(text.contains("MCX or net?"), "{text}");
    assert!(mcx_or_net(&text), "{text}");
    assert!(!text.contains("149450"), "never echoes member text: {text}");
    assert!(rec.applies.is_empty());
    assert!(rec.extracts.is_empty() && rec.requests.is_empty());
}

/// AC9, AC11: an `AMBIGUOUS` apply of a top-up or a fix opens one ask and sends its question;
/// the fix payload keeps the candidate ids, escaped.
#[tokio::test]
async fn cr176_ambiguous_apply_opens_one_ask() {
    let (ack, rec) = run(
        Setup {
            apply: ApplyMode::Fail(ErrorCode::Ambiguous),
            ..Setup::kind(None)
        },
        Some(top_up("total", 10, None)),
        None,
        None,
        Some(AskSetup::ok()),
        wa("m-total", "Total 10", SENDER, None),
    )
    .await;
    assert_eq!(ack, InboundAck::Accepted { eyes: true });
    {
        let rec = lock(&rec);
        assert_eq!(rec.applies.len(), 1);
        assert_eq!(rec.opens.len(), 1);
        assert_eq!(rec.opens[0].kind, AskKind::Ambiguous);
        assert_eq!(rec.opens[0].claim_key.as_deref(), Some("m-total"));
        assert_eq!(rec.opens[0].payload, "{\"reason\":\"top_up_target\"}");
        let text = one_question(&rec, "m-total", "Q-009");
        assert!(text.contains("booking"), "{text}");
    }

    let (ack, rec) = run(
        Setup {
            apply: ApplyMode::Candidates(&["41", "4\"2"]),
            ..Setup::kind(Some("fix"))
        },
        None,
        None,
        None,
        Some(AskSetup::ok()),
        wa("m-fix", "Mcx price 3 peti - 177008", SENDER, Some("OPENER")),
    )
    .await;
    assert_eq!(ack, InboundAck::Accepted { eyes: true });
    let rec = lock(&rec);
    assert_eq!(rec.applies.len(), 1);
    assert_eq!(rec.opens.len(), 1);
    assert_eq!(
        rec.opens[0].payload,
        "{\"reason\":\"fix_target\",\"candidates\":[\"41\",\"4\\\"2\"]}"
    );
    let text = one_question(&rec, "m-fix", "Q-009");
    assert!(text.contains("fix"), "{text}");
}

/// The ask payload stays within the 4 KB ask limit however many candidates there are.
#[tokio::test]
async fn cr176_ask_payload_within_4kb() {
    let ids: Vec<&'static str> = (0..2_000)
        .map(|i| &*Box::leak(format!("{}", 1_000_000_000_000_i64 + i).into_boxed_str()))
        .collect();
    let ids: &'static [&'static str] = Box::leak(ids.into_boxed_slice());
    let (_, rec) = run(
        Setup {
            apply: ApplyMode::Candidates(ids),
            ..Setup::kind(Some("fix"))
        },
        None,
        None,
        None,
        Some(AskSetup::ok()),
        wa("m-many", "Mcx price 159320", SENDER, Some("OPENER")),
    )
    .await;
    let rec = lock(&rec);
    assert_eq!(rec.opens.len(), 1);
    let payload = &rec.opens[0].payload;
    assert!(payload.len() <= 4096, "{}", payload.len());
    assert!(payload.ends_with("]}"), "{payload}");
    one_question(&rec, "m-many", "Q-009");
}

/// AC3: when an ask already has the message id as its claim key, no second `open` happens and its
/// question is sent again.
#[tokio::test]
async fn cr176_existing_ask_is_reused() {
    let (_, rec) = run(
        bare(),
        None,
        None,
        None,
        Some(AskSetup {
            lookup: Ok(Some(AskRef::new(AskId::new(5), "Q-005"))),
            ..AskSetup::ok()
        }),
        wa("m-again", "149450", SENDER, None),
    )
    .await;
    let rec = lock(&rec);
    assert_eq!(rec.ask_lookups, vec!["m-again".to_owned()]);
    assert!(rec.opens.is_empty(), "{:?}", rec.opens);
    let text = one_question(&rec, "m-again", "Q-005");
    assert!(mcx_or_net(&text), "{text}");
}

/// A lookup or `open` error is the code's note; a lost lease writes nothing.
#[tokio::test]
async fn cr176_ask_errors() {
    for (setup, opens) in [
        (
            AskSetup {
                lookup: Err(ErrorCode::Busy),
                ..AskSetup::ok()
            },
            0,
        ),
        (
            AskSetup {
                open: Err(ErrorCode::Busy),
                ..AskSetup::ok()
            },
            1,
        ),
    ] {
        let (_, rec) = run(
            bare(),
            None,
            None,
            None,
            Some(setup),
            wa("m-busy", "149450", SENDER, None),
        )
        .await;
        let rec = lock(&rec);
        assert_eq!(rec.opens.len(), opens);
        only_note(&rec, "m-busy", ErrorCode::Busy, 503);
    }

    let (_, rec) = run(
        bare(),
        None,
        None,
        None,
        Some(AskSetup {
            open: Err(ErrorCode::ClaimLeaseLost),
            ..AskSetup::ok()
        }),
        wa("m-lost", "149450", SENDER, None),
    )
    .await;
    let rec = lock(&rec);
    assert_eq!(rec.opens.len(), 1);
    assert!(rec.notes.is_empty());
    assert!(rec.enqueues.is_empty());
    assert!(rec.finishes.is_empty());
}

/// AC4: without `with_asks`, `10 more`, `Total 10` and `149450` are chat with no eyes, and an
/// `AMBIGUOUS` fix closes 200 with no reply.
#[tokio::test]
async fn cr176_without_asks_nothing_changes() {
    for (id, text, intent) in [
        (
            "m-more",
            "10 more",
            Some(top_up("more", 10, Some("OPENER"))),
        ),
        ("m-total", "Total 10", Some(top_up("total", 10, None))),
    ] {
        let reply_to = intent.as_ref().and_then(|i| i.reply_to_msg_id.clone());
        let (ack, rec) = run(
            Setup::kind(None),
            intent,
            None,
            None,
            None,
            wa(id, text, SENDER, reply_to.as_deref()),
        )
        .await;
        assert_eq!(ack, InboundAck::Accepted { eyes: false }, "{text}");
        only_chat_close(&lock(&rec), id);
    }

    let (ack, rec) = run(
        bare(),
        None,
        None,
        None,
        None,
        wa("m-bare", "149450", SENDER, None),
    )
    .await;
    assert_eq!(ack, InboundAck::Accepted { eyes: false });
    only_chat_close(&lock(&rec), "m-bare");

    let (ack, rec) = run(
        Setup {
            apply: ApplyMode::Fail(ErrorCode::Ambiguous),
            ..Setup::kind(Some("fix"))
        },
        None,
        None,
        None,
        None,
        wa("m-fix", "Mcx price 159320", SENDER, None),
    )
    .await;
    assert_eq!(ack, InboundAck::Accepted { eyes: true });
    let rec = lock(&rec);
    assert_eq!(rec.applies.len(), 1);
    assert!(rec.notes.is_empty());
    assert!(rec.enqueues.is_empty(), "{:?}", rec.enqueues);
    assert_eq!(rec.finishes, finished("m-fix", 200));
    assert_eq!(rec.commits, 1);
}

/// AC5: a reply `net` (or `MCX`, or a bare number) to a question writes nothing, makes no AI call
/// and opens no ask; a settle_prem premium reply that reads as a bare number still reaches M38.
#[tokio::test]
async fn cr176_answers_stay_harmless() {
    for (setup, text) in [
        (Setup::kind(None), "net"),
        (ai_unknown(), "net"),
        (ai_unknown(), "MCX"),
        (bare(), "149450"),
    ] {
        let (ack, rec) = run(
            setup,
            None,
            Some(CutSetup::ok()),
            Some(AiSetup::deal("trade")),
            Some(AskSetup::ok()),
            wa("m-net", text, Y, Some("QUESTION")),
        )
        .await;
        assert_eq!(ack, InboundAck::Accepted { eyes: false }, "{text}");
        let rec = lock(&rec);
        assert!(rec.requests.is_empty() && rec.extracts.is_empty(), "{text}");
        assert!(rec.opens.is_empty() && rec.ask_lookups.is_empty(), "{text}");
        only_chat_close(&rec, "m-net");
    }

    let (ack, rec) = run(
        bare(),
        None,
        Some(CutSetup::ok()),
        Some(AiSetup::deal("trade")),
        Some(AskSetup::ok()),
        wa("m-prem", "300", Y, Some(ASKMSG)),
    )
    .await;
    assert_eq!(ack, InboundAck::Accepted { eyes: false });
    let rec = lock(&rec);
    assert_eq!(rec.confirms.len(), 1);
    assert_eq!(rec.confirms[0].2, "30000");
    assert!(rec.opens.is_empty() && rec.applies.is_empty());
}

/// The code parser cannot read the text at all.
fn ai_unknown() -> Setup {
    let mut setup = Setup::kind(None);
    setup.parse = Err(ParseErr::Unknown);
    setup
}

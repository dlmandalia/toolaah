//! CR-175 tests: the AI fallback (`InboundFlow::with_ai`) over `MockAiAdapter` (or a never-answering
//! adapter for the deadline case) and a fake `WaIntentCodec`.

use async_trait::async_trait;
use toolaah_ports::{AiAdapter, ExtractRequest, ExtractResponse, ExtractStatus, MockAiAdapter};
use toolaah_wa_flow::inbound_flow::WaIntentCodec;

use super::*;

/// One `WaIntentCodec::request` call: chat, text, claim key, attempt id, cloud and local ms.
pub(super) type RequestArgs = (String, String, String, i32, u32, u32);

/// What the adapter does with a request.
#[derive(Clone, Copy)]
pub(super) enum Extract {
    /// `ok` with a `json` object.
    Json,
    /// `ok` with no `json`.
    NoJson,
    /// `Err` with this code.
    Fail(ErrorCode),
    /// Never answers (a hand-written adapter: the mock cannot pend).
    Pending,
}

/// The `with_ai` inputs: how the codec and the adapter answer.
#[derive(Clone, Copy)]
pub(super) struct AiSetup {
    /// `Ok(true)` = a request, `Ok(false)` = not eligible, `Err` = that code.
    request: Result<bool, ErrorCode>,
    extract: Extract,
    /// `Ok(Some(kind))` = an intent of that kind, `Ok(None)` = a non-deal, `Err` = that code.
    intent: Result<Option<&'static str>, ErrorCode>,
}

impl AiSetup {
    pub(super) fn deal(kind: &'static str) -> AiSetup {
        AiSetup {
            request: Ok(true),
            extract: Extract::Json,
            intent: Ok(Some(kind)),
        }
    }

    pub(super) fn ports(
        self,
        rec: &Arc<Mutex<Rec>>,
    ) -> (Arc<dyn AiAdapter>, Arc<dyn WaIntentCodec>) {
        let codec = Arc::new(FakeCodec {
            rec: Arc::clone(rec),
            request: self.request,
            intent: self.intent,
        });
        let adapter: Arc<dyn AiAdapter> = match self.extract {
            Extract::Pending => Arc::new(PendingAi {
                rec: Arc::clone(rec),
            }),
            mode => {
                let mut m = MockAiAdapter::new();
                let r = Arc::clone(rec);
                m.expect_extract().returning(move |req| {
                    lock(&r).extracts.push(req);
                    match mode {
                        Extract::Fail(code) => Err(Error::new(code, "fake extract")),
                        Extract::NoJson => Ok(ExtractResponse::new(ExtractStatus::Ok, 800, 0)),
                        _ => {
                            let mut res = ExtractResponse::new(ExtractStatus::Ok, 800, 0);
                            res.json = Some("{\"kind\":\"booking\"}".to_owned());
                            Ok(res)
                        }
                    }
                });
                Arc::new(m)
            }
        };
        (adapter, codec)
    }
}

struct FakeCodec {
    rec: Arc<Mutex<Rec>>,
    request: Result<bool, ErrorCode>,
    intent: Result<Option<&'static str>, ErrorCode>,
}

impl WaIntentCodec for FakeCodec {
    fn request(
        &self,
        chat_jid: &str,
        text: &str,
        claim_key: &str,
        attempt_id: i32,
        cloud_window_ms: u32,
        local_deadline_ms: u32,
    ) -> Result<Option<ExtractRequest>, Error> {
        lock(&self.rec).requests.push((
            chat_jid.to_owned(),
            text.to_owned(),
            claim_key.to_owned(),
            attempt_id,
            cloud_window_ms,
            local_deadline_ms,
        ));
        match self.request {
            Err(code) => Err(Error::new(code, "fake request")),
            Ok(false) => Ok(None),
            Ok(true) => {
                let mut req = ExtractRequest::default();
                req.job = "wa_intent".to_owned();
                req.input = format!("{{\"text\":\"{text}\"}}");
                req.claim_key = claim_key.to_owned();
                req.attempt_id = attempt_id;
                req.cloud_window_ms = cloud_window_ms;
                req.local_deadline_ms = local_deadline_ms;
                Ok(Some(req))
            }
        }
    }

    fn intent(&self, json: &str) -> Result<Option<Intent>, Error> {
        lock(&self.rec).answers.push(json.to_owned());
        match self.intent {
            Err(code) => Err(Error::new(code, "fake intent")),
            Ok(kind) => Ok(kind.map(|k| {
                let mut intent = Intent::default();
                intent.kind = Some(k.to_owned());
                intent.reply_to_msg_id = Some("from-the-model".to_owned());
                intent
            })),
        }
    }
}

/// An adapter that records the request and never answers.
struct PendingAi {
    rec: Arc<Mutex<Rec>>,
}

#[async_trait]
impl AiAdapter for PendingAi {
    async fn extract(&self, req: ExtractRequest) -> Result<ExtractResponse, Error> {
        lock(&self.rec).extracts.push(req);
        std::future::pending().await
    }
}

/// The code parser cannot read the text at all.
fn unknown() -> Setup {
    let mut setup = Setup::kind(None);
    setup.parse = Err(ParseErr::Unknown);
    setup
}

const UNREADABLE: &str = "ek peti usha ko -400";

/// One message through a fresh flow with `with_ai`; the ack and the record once its task has run.
async fn run_ai(
    setup: Setup,
    ai: Option<AiSetup>,
    cut: Option<CutSetup>,
    m: WaInbound,
) -> (InboundAck, Arc<Mutex<Rec>>) {
    let h = build_with(setup, None, cut, ai);
    let ack = h.flow.inbound(m, 20, BUDGET).await;
    settle().await;
    (
        ack.map_err(|e| e.code).unwrap_or_else(|c| panic!("{c}")),
        h.rec,
    )
}

/// R9.1: unknown text gets no eyes, one extract, then a 👀 `WaReact` and one apply of the mapped
/// intent with the 👍; the reply-to comes from the WA message, not the model.
#[tokio::test]
async fn cr175_ai_deal_is_applied_after_eyes() {
    for kind in ["trade", "fix", "cancel"] {
        let (ack, rec) = run_ai(
            unknown(),
            Some(AiSetup::deal(kind)),
            None,
            wa("m-ai", UNREADABLE, SENDER, None),
        )
        .await;
        assert_eq!(ack, InboundAck::Accepted { eyes: false }, "{kind}");
        let rec = lock(&rec);
        assert_eq!(rec.extracts.len(), 1, "{kind}");
        assert_eq!(rec.answers, vec!["{\"kind\":\"booking\"}".to_owned()]);
        assert_eq!(rec.enqueues.len(), 1, "{kind}: {:?}", rec.enqueues);
        let (k, payload) = &rec.enqueues[0];
        assert_eq!(*k, OutboxKind::WaReact);
        assert_eq!(
            payload,
            &format!("{{\"chat_jid\":\"{CHAT}\",\"reply_to\":\"m-ai\",\"emoji\":\"👀\"}}")
        );
        assert_eq!(rec.commits, 1, "the 👀 txn");
        assert_eq!(rec.applies.len(), 1, "{kind}");
        let call = &rec.applies[0];
        assert_eq!(call.kind.as_deref(), Some(kind));
        assert_eq!(call.enqueued_before, 1, "👀 is committed before the apply");
        assert_eq!(call.key, "m-ai");
        assert_eq!(call.attempt_id, 1);
        assert_eq!(call.ctx.source, Source::Wa);
        assert_eq!(call.ctx.actor, SENDER);
        assert_eq!(call.ctx.msg_id.as_deref(), Some("m-ai"));
        assert_eq!(call.react.emoji, "👍");
        assert_eq!(call.react.msg_id, "m-ai");
        assert_eq!(call.reply_to, None, "not taken from the model");
        assert!(rec.finishes.is_empty(), "the apply marks the claim DONE");
        assert!(rec.notes.is_empty());
    }

    // A reply's id is set from the WA message.
    let (_, rec) = run_ai(
        unknown(),
        Some(AiSetup::deal("trade")),
        None,
        wa("m-ai-r", UNREADABLE, SENDER, Some("ORIG")),
    )
    .await;
    assert_eq!(lock(&rec).applies[0].reply_to.as_deref(), Some("ORIG"));

    // A failed apply after the 👀 is the code's note, as on the code path.
    let (_, rec) = run_ai(
        Setup {
            apply: ApplyMode::Fail(ErrorCode::Validation),
            ..unknown()
        },
        Some(AiSetup::deal("trade")),
        None,
        wa("m-ai-bad", UNREADABLE, SENDER, None),
    )
    .await;
    let rec = lock(&rec);
    assert_eq!(rec.applies.len(), 1);
    assert_eq!(rec.notes, vec![ErrorCode::Validation]);
    assert_eq!(rec.finishes, finished("m-ai-bad", 422));
}

/// A non-deal answer (none, or a kind outside the deal kinds) is chat: close 200, nothing else.
#[tokio::test]
async fn cr175_ai_non_deal_is_chat() {
    for intent in [Ok(None), Ok(Some("top_up"))] {
        let (ack, rec) = run_ai(
            unknown(),
            Some(AiSetup {
                intent,
                ..AiSetup::deal("trade")
            }),
            None,
            wa("m-ai-chat", "Good morning", SENDER, None),
        )
        .await;
        assert_eq!(ack, InboundAck::Accepted { eyes: false });
        let rec = lock(&rec);
        assert_eq!(rec.extracts.len(), 1, "{intent:?}");
        only_chat_close(&rec, "m-ai-chat");
    }
}

/// R9.2: an extract error (exhausted, deadline, internal), an answer with no `json` and an invalid
/// answer each give no apply, one group note and the claim closed with the code's status; a lost
/// lease writes nothing.
#[tokio::test]
async fn cr175_ai_failures_write_only_the_note() {
    for (extract, intent, code, status) in [
        (
            Extract::Fail(ErrorCode::AiExhausted),
            Ok(Some("trade")),
            ErrorCode::AiExhausted,
            422,
        ),
        (
            Extract::Fail(ErrorCode::Deadline),
            Ok(Some("trade")),
            ErrorCode::Deadline,
            504,
        ),
        (
            Extract::Fail(ErrorCode::Internal),
            Ok(Some("trade")),
            ErrorCode::Internal,
            500,
        ),
        (
            Extract::NoJson,
            Ok(Some("trade")),
            ErrorCode::Validation,
            422,
        ),
        (
            Extract::Json,
            Err(ErrorCode::Validation),
            ErrorCode::Validation,
            422,
        ),
    ] {
        let (ack, rec) = run_ai(
            unknown(),
            Some(AiSetup {
                request: Ok(true),
                extract,
                intent,
            }),
            None,
            wa("m-ai-fail", UNREADABLE, SENDER, None),
        )
        .await;
        assert_eq!(ack, InboundAck::Accepted { eyes: false });
        let rec = lock(&rec);
        assert_eq!(rec.extracts.len(), 1, "{code}");
        only_note(&rec, "m-ai-fail", code, status);
    }

    let (_, rec) = run_ai(
        unknown(),
        Some(AiSetup {
            extract: Extract::Fail(ErrorCode::ClaimLeaseLost),
            ..AiSetup::deal("trade")
        }),
        None,
        wa("m-ai-lost", UNREADABLE, SENDER, None),
    )
    .await;
    let rec = lock(&rec);
    assert_eq!(rec.extracts.len(), 1);
    zero_writes(&rec);
    assert!(rec.notes.is_empty());
}

/// A codec that finds the message not eligible, or cannot build the request, makes no call: chat.
#[tokio::test]
async fn cr175_ai_request_none_or_err_is_chat() {
    for request in [Ok(false), Err(ErrorCode::NotFound)] {
        let (_, rec) = run_ai(
            unknown(),
            Some(AiSetup {
                request,
                ..AiSetup::deal("trade")
            }),
            None,
            wa("m-ai-off", UNREADABLE, SENDER, None),
        )
        .await;
        let rec = lock(&rec);
        assert_eq!(rec.requests.len(), 1, "{request:?}");
        assert!(rec.extracts.is_empty(), "{request:?}");
        only_chat_close(&rec, "m-ai-off");
    }
}

/// R9.3: without `with_ai` an unknown text is chat: close 200, no reply.
#[tokio::test]
async fn cr175_without_ai_unknown_text_is_chat() {
    let (ack, rec) = run_ai(
        unknown(),
        None,
        None,
        wa("m-no-ai", UNREADABLE, SENDER, None),
    )
    .await;
    assert_eq!(ack, InboundAck::Accepted { eyes: false });
    let rec = lock(&rec);
    assert!(rec.requests.is_empty());
    assert!(rec.extracts.is_empty());
    only_chat_close(&rec, "m-no-ai");
}

/// R9.4: a code-parsed deal, `Ambiguous`, `WrongGroup`, `top_up`, an edited or media message and
/// a reply on the answer path never reach the codec or the adapter.
#[tokio::test]
async fn cr175_code_paths_make_no_ai_call() {
    let (ack, rec) = run_ai(
        Setup::kind(Some("trade")),
        Some(AiSetup::deal("trade")),
        None,
        wa("m-code", "1 peti -400 Usha Jwels", SENDER, None),
    )
    .await;
    assert_eq!(ack, InboundAck::Accepted { eyes: true });
    {
        let rec = lock(&rec);
        assert!(rec.requests.is_empty() && rec.extracts.is_empty());
        assert_eq!(rec.applies.len(), 1);
        assert!(rec.enqueues.is_empty(), "no 👀 row on the code path");
    }

    for err in [ParseErr::Ambiguous("mcx", "net"), ParseErr::WrongGroup] {
        let mut setup = Setup::kind(None);
        setup.parse = Err(err);
        let (ack, rec) = run_ai(
            setup,
            Some(AiSetup::deal("trade")),
            None,
            wa("m-amb", "150169", SENDER, None),
        )
        .await;
        assert_eq!(ack, InboundAck::Accepted { eyes: false });
        let rec = lock(&rec);
        assert!(
            rec.requests.is_empty() && rec.extracts.is_empty(),
            "{err:?}"
        );
        only_chat_close(&rec, "m-amb");
    }

    let (_, rec) = run_ai(
        Setup::kind(Some("top_up")),
        Some(AiSetup::deal("trade")),
        None,
        wa("m-top", "Total 10", SENDER, None),
    )
    .await;
    {
        let rec = lock(&rec);
        assert!(rec.requests.is_empty() && rec.extracts.is_empty());
        only_chat_close(&rec, "m-top");
    }

    let mut edited = wa("m-edit", UNREADABLE, SENDER, None);
    edited.edited = true;
    let mut media = wa("m-media", UNREADABLE, SENDER, None);
    media.media_ref = Some("media-1".to_owned());
    for m in [edited, media] {
        let id = m.msg_id.clone();
        let (_, rec) = run_ai(unknown(), Some(AiSetup::deal("trade")), None, m).await;
        let rec = lock(&rec);
        assert!(rec.requests.is_empty() && rec.extracts.is_empty(), "{id}");
        if id == "m-media" {
            // CR-177: a media message is never chat; with no `with_files` it is VALIDATION.
            assert_eq!(rec.notes, vec![ErrorCode::Validation]);
            assert_eq!(rec.finishes, finished(&id, 422));
            assert!(rec.applies.is_empty());
        } else {
            only_chat_close(&rec, &id);
        }
    }

    // With `with_qty_cut`, an unknown reply with text stays on the answer path.
    let (_, rec) = run_ai(
        unknown(),
        Some(AiSetup::deal("trade")),
        Some(CutSetup::ok()),
        wa("m-ans", "300", Y, Some(ASKMSG)),
    )
    .await;
    let rec = lock(&rec);
    assert!(rec.requests.is_empty() && rec.extracts.is_empty());
    assert_eq!(rec.confirms.len(), 1);
}

/// R9.5: a second inbound for the same msg id while its task runs makes no second extract, and a
/// `Claim::Done` replay makes none; the deal is applied once.
#[tokio::test]
async fn cr175_duplicate_extracts_and_applies_once() {
    let h = build_with(
        Setup {
            apply: ApplyMode::Gate,
            ..unknown()
        },
        None,
        None,
        Some(AiSetup::deal("trade")),
    );
    let m = wa("m-dup", UNREADABLE, SENDER, None);
    let first = h.flow.inbound(m.clone(), 20, BUDGET).await;
    settle().await;
    let second = h.flow.inbound(m, 40, BUDGET).await;
    assert_eq!(first, Ok(InboundAck::Accepted { eyes: false }));
    assert_eq!(second, first);
    settle().await;
    h.gate.notify_waiters();
    settle().await;
    {
        let rec = lock(&h.rec);
        assert_eq!(rec.extracts.len(), 1);
        assert_eq!(rec.applies.len(), 1);
        assert_eq!(rec.enqueues.len(), 1, "one 👀");
    }

    let mut stored = StoredResult::default();
    stored.http_status = Some(200);
    let h = build_with(
        Setup {
            claim: Ok(Claim::Done(stored.clone())),
            ..unknown()
        },
        None,
        None,
        Some(AiSetup::deal("trade")),
    );
    let ack = h
        .flow
        .inbound(wa("m-dup", UNREADABLE, SENDER, None), 20, BUDGET)
        .await;
    assert_eq!(ack, Ok(InboundAck::Replay(stored)));
    settle().await;
    let rec = lock(&h.rec);
    assert!(rec.requests.is_empty() && rec.extracts.is_empty());
    zero_writes(&rec);
}

/// R9.6: the task deadline firing during a slow extract gives no apply, no 👀 and no close.
#[tokio::test]
async fn cr175_deadline_during_extract_writes_nothing() {
    let h = build_with(
        unknown(),
        None,
        None,
        Some(AiSetup {
            extract: Extract::Pending,
            ..AiSetup::deal("trade")
        }),
    );
    let ack = h
        .flow
        .inbound(wa("m-slow", UNREADABLE, SENDER, None), 20, BUDGET)
        .await;
    assert_eq!(ack, Ok(InboundAck::Accepted { eyes: false }));
    settle().await;
    assert_eq!(lock(&h.rec).extracts.len(), 1);
    h.clock.advance(TASK_DEADLINE);
    settle().await;
    let rec = lock(&h.rec);
    zero_writes(&rec);
    assert!(rec.notes.is_empty());
    assert!(rec.answers.is_empty());
}

/// R9.7: the request carries the msg id as claim key, the claim's `attempt_id` and the windows
/// from t0: cloud up to t0 + 5.85 s, local `min(12 s, task_deadline - now - 2.15 s)`.
#[tokio::test]
async fn cr175_request_carries_claim_and_windows() {
    for (elapsed, budget, cloud, local) in [
        (300, 1_000, 5_550, 12_000),
        (6_000, 8_000, 0, 12_000),
        (50_000, 57_000, 0, 5_700),
    ] {
        let h = build_with(
            Setup {
                claim: Ok(in_progress(4)),
                ..unknown()
            },
            None,
            None,
            Some(AiSetup::deal("trade")),
        );
        // Monotonic 70 s, so t0 = now - elapsed never saturates.
        h.clock.advance(Duration::from_secs(60));
        let _ = h
            .flow
            .inbound(wa("m-req", UNREADABLE, SENDER, None), elapsed, budget)
            .await;
        settle().await;
        let rec = lock(&h.rec);
        assert_eq!(
            rec.requests,
            vec![(
                CHAT.to_owned(),
                UNREADABLE.to_owned(),
                "m-req".to_owned(),
                4,
                cloud,
                local
            )],
            "elapsed {elapsed}"
        );
        assert_eq!(rec.extracts.len(), 1);
        let req = &rec.extracts[0];
        assert_eq!(req.claim_key, "m-req");
        assert_eq!(req.attempt_id, 4);
        assert_eq!(
            (req.cloud_window_ms, req.local_deadline_ms),
            (cloud, local),
            "elapsed {elapsed}"
        );
    }
}

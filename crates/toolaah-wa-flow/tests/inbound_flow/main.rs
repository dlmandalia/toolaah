//! U1.57 tests: `InboundFlow` (M24) over `toolaah-ports` mocks, a fake `ApplyDeal` and a fake clock.
//! CR-165 adds the qty-cut and answer routes over a fake `QtyCutLookup` and `MockSettleService`.
//! CR-175 adds the AI fallback over `MockAiAdapter` and a fake `WaIntentCodec` (`ai.rs`).
//! CR-176 adds top-ups, bare numbers and the ask step over a fake `Asks` and `AskLookup` (`asks.rs`).
//! CR-177 adds the file path over fake file seams (`files.rs`).
//! CR-188 adds the premium ask after an apply that reports awaiting premium (`asks.rs`).
// `Error` is >= 256 bytes by contract (04-lld/00-error-codes §1); the mock closures return it.
#![allow(clippy::result_large_err)]

mod ai;
mod asks;
mod files;

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use toolaah_ports::{
    AskOpen, AskRef, Claim, Clock, Error, ErrorCode, FieldErr, InboundAck, Intent, IstDate, MockDb,
    MockIdem, MockNotify, MockOutbox, MockSettleService, MockTx, MockWaParse, Mono, OutboxKind,
    ParseErr, QtyCut, Settlement, SettlementId, Source, StoredResult, Tx, UtcTime, WaFlow,
    WaInbound, WriteCtx,
};
use toolaah_types::{AskId, Money, OutboxId, Qty, TradeId, Version};
use toolaah_wa_flow::inbound_flow::{
    Applied, ApplyDeal, ApplyFuture, AwaitingPremium, CutTrade, InboundFlow, LookupFuture,
    MAX_TASKS, QtyCutLookup, Reaction, TaskLimit,
};

const CHAT: &str = "120363000000000001@g.us";
const SENDER: &str = "919800000001";
const BUDGET: u32 = 300;
/// task_deadline = t0 + 57.85 s (04-lld/00-claim-state §1).
const TASK_DEADLINE: Duration = Duration::from_millis(57_850);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Test clock: monotonic time moves only on `advance`, which wakes every sleeper to re-check.
#[derive(Clone, Default)]
struct TestClock {
    state: Arc<Mutex<(Duration, Vec<Waker>)>>,
}

impl TestClock {
    fn at(start: Duration) -> TestClock {
        let clock = TestClock::default();
        lock(&clock.state).0 = start;
        clock
    }

    fn advance(&self, d: Duration) {
        let wakers = {
            let mut s = lock(&self.state);
            s.0 += d;
            std::mem::take(&mut s.1)
        };
        for w in wakers {
            w.wake();
        }
    }
}

struct TestSleep {
    state: Arc<Mutex<(Duration, Vec<Waker>)>>,
    deadline: Duration,
}

impl Future for TestSleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut s = lock(&self.state);
        if s.0 >= self.deadline {
            return Poll::Ready(());
        }
        s.1.push(cx.waker().clone());
        Poll::Pending
    }
}

impl Clock for TestClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(1_764_000_000_000_000)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(lock(&self.state).0)
    }

    fn sleep_until(&self, deadline: Mono) -> toolaah_clock_sleep::Sleep {
        Box::pin(TestSleep {
            state: Arc::clone(&self.state),
            deadline: deadline.as_duration(),
        })
    }
}

/// `toolaah_clock::Sleep` spelled out: the crate is reached through `toolaah-ports` only.
mod toolaah_clock_sleep {
    pub type Sleep = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'static>>;
}

/// One `ApplyDeal::apply` call as the fake saw it.
#[derive(Clone, Debug)]
struct ApplyCall {
    kind: Option<String>,
    ctx: WriteCtx,
    key: String,
    attempt_id: i32,
    react: Reaction,
    /// The intent's `reply_to_msg_id` (CR-175).
    reply_to: Option<String>,
    /// How many enqueues the flow had made when apply was called (CR-175).
    enqueued_before: usize,
}

/// What the fake apply does once called.
#[derive(Clone, Copy)]
enum ApplyMode {
    Ok,
    Fail(ErrorCode),
    /// Never resolves; only the deadline ends the task.
    Pending,
    /// Resolves `Ok` once `Rec::gate` is opened.
    Gate,
    /// `AMBIGUOUS` with one `candidates[i]` field per id, as `route_fix` gives (CR-176).
    Candidates(&'static [&'static str]),
    /// `Ok`, a booking saved awaiting premium: [`awaiting`] (CR-188).
    AwaitingPremium,
}

/// The booking a premium ask names in these tests: GC-03a's trade 41 (CR-188).
fn awaiting() -> AwaitingPremium {
    AwaitingPremium {
        trade_id: TradeId::new(41),
        trade_ref: "T-0041".to_owned(),
        party: "Chintamani".to_owned(),
        quantity: "7 peti".to_owned(),
    }
}

/// Every port call the flow made, in one place.
#[derive(Default)]
struct Rec {
    claims: Vec<(String, Mono)>,
    parses: usize,
    finishes: Vec<(String, i32, StoredResult)>,
    enqueues: Vec<(OutboxKind, String)>,
    commits: usize,
    notes: Vec<ErrorCode>,
    applies: Vec<ApplyCall>,
    /// `QtyCutLookup::trade_by_ref` arguments.
    refs: Vec<String>,
    /// `QtyCutLookup::settle_ask_for_reply` arguments.
    replies: Vec<(String, String)>,
    /// `SettleService::qty_cut` calls.
    cuts: Vec<(WriteCtx, TradeId, Option<Version>, QtyCut)>,
    /// `SettleService::confirm` calls.
    confirms: Vec<(WriteCtx, AskId, String)>,
    /// `WaIntentCodec::request` arguments (CR-175).
    requests: Vec<ai::RequestArgs>,
    /// `AiAdapter::extract` requests (CR-175).
    extracts: Vec<toolaah_ports::ExtractRequest>,
    /// `WaIntentCodec::intent` arguments (CR-175).
    answers: Vec<String>,
    /// `AskLookup::ask_for_claim` arguments (CR-176).
    ask_lookups: Vec<String>,
    /// `Asks::open` calls (CR-176).
    opens: Vec<AskOpen>,
}

struct FakeApply {
    rec: Arc<Mutex<Rec>>,
    mode: ApplyMode,
    gate: Arc<tokio::sync::Notify>,
}

impl ApplyDeal for FakeApply {
    fn apply<'a>(
        &'a self,
        intent: Intent,
        ctx: WriteCtx,
        key: &'a str,
        attempt_id: i32,
        react: Reaction,
    ) -> ApplyFuture<'a> {
        let mut rec = lock(&self.rec);
        let enqueued_before = rec.enqueues.len();
        rec.applies.push(ApplyCall {
            kind: intent.kind,
            ctx,
            key: key.to_owned(),
            attempt_id,
            react,
            reply_to: intent.reply_to_msg_id,
            enqueued_before,
        });
        drop(rec);
        let mode = self.mode;
        let gate = Arc::clone(&self.gate);
        Box::pin(async move {
            match mode {
                ApplyMode::Ok => Ok(Applied::Done),
                ApplyMode::Fail(code) => Err(Error::new(code, "fake apply")),
                ApplyMode::Pending => std::future::pending().await,
                ApplyMode::Gate => {
                    gate.notified().await;
                    Ok(Applied::Done)
                }
                ApplyMode::Candidates(ids) => {
                    let mut err = Error::new(ErrorCode::Ambiguous, "fake apply");
                    err.fields = ids
                        .iter()
                        .enumerate()
                        .map(|(i, id)| FieldErr::new(format!("candidates[{i}]"), *id))
                        .collect();
                    Err(err)
                }
                ApplyMode::AwaitingPremium => Ok(Applied::AwaitingPremium(awaiting())),
            }
        })
    }
}

/// How the mocked ports answer.
struct Setup {
    claim: Result<Claim, ErrorCode>,
    /// `None` = parse returns this error; `Some(kind)` = an `Intent` with that kind.
    parse: Result<Option<&'static str>, ParseErr>,
    apply: ApplyMode,
    finish: Result<(), ErrorCode>,
    note: &'static str,
    /// The claim every `claim` after the first answers, when set (CR-188 redelivery).
    later_claim: Option<Claim>,
    /// What every outbox `enqueue` answers after it is recorded (CR-196).
    enqueue: Result<(), ErrorCode>,
    /// The shared task limit given through `with_task_limit`, when set (#967).
    limit: Option<TaskLimit>,
}

impl Setup {
    fn kind(kind: Option<&'static str>) -> Setup {
        Setup {
            claim: Ok(in_progress(1)),
            parse: Ok(kind),
            apply: ApplyMode::Ok,
            finish: Ok(()),
            note: "Could not save that. Please check and resend.",
            later_claim: None,
            enqueue: Ok(()),
            limit: None,
        }
    }
}

fn in_progress(attempt_id: i32) -> Claim {
    Claim::InProgress {
        lease: Mono::from_duration(Duration::from_millis(62_850)),
        attempt_id,
    }
}

struct Harness {
    flow: Arc<dyn WaFlow>,
    rec: Arc<Mutex<Rec>>,
    clock: TestClock,
    gate: Arc<tokio::sync::Notify>,
}

fn harness(setup: Setup) -> Harness {
    build(setup, None, None)
}

/// `harness`, with `intent` as every parse answer when set, and `with_qty_cut` on the fake lookup
/// and a mock M38 answering as `cut` says when set.
fn build(setup: Setup, intent: Option<Intent>, cut: Option<CutSetup>) -> Harness {
    build_with(setup, intent, cut, None)
}

/// `build`, plus `with_ai` on the adapter and codec `ai` makes over the record when set (CR-175).
fn build_with(
    setup: Setup,
    intent: Option<Intent>,
    cut: Option<CutSetup>,
    ai: Option<ai::AiSetup>,
) -> Harness {
    build_all(setup, intent, cut, ai, None)
}

/// `build_with`, plus `with_asks` on the fake `Asks` and `AskLookup` `asks` makes when set (CR-176).
fn build_all(
    setup: Setup,
    intent: Option<Intent>,
    cut: Option<CutSetup>,
    ai: Option<ai::AiSetup>,
    asks: Option<asks::AskSetup>,
) -> Harness {
    let rec = Arc::new(Mutex::new(Rec::default()));
    let clock = TestClock::at(Duration::from_secs(10));
    let gate = Arc::new(tokio::sync::Notify::new());

    let mut idem = MockIdem::new();
    let r = Arc::clone(&rec);
    let claim = setup.claim.clone();
    let later_claim = setup.later_claim.clone();
    idem.expect_claim().returning(move |key, t0| {
        let mut rec = lock(&r);
        rec.claims.push((key.to_owned(), t0));
        match &later_claim {
            Some(later) if rec.claims.len() > 1 => Ok(later.clone()),
            _ => claim.clone().map_err(|c| Error::new(c, "fake claim")),
        }
    });
    let r = Arc::clone(&rec);
    let finish = setup.finish;
    idem.expect_finish()
        .returning(move |_, key, attempt_id, result| {
            lock(&r).finishes.push((key.to_owned(), attempt_id, result));
            finish.map_err(|c| Error::new(c, "fake finish"))
        });

    let mut parse = MockWaParse::new();
    let r = Arc::clone(&rec);
    let answer = setup.parse;
    parse.expect_parse().returning(move |_, _| {
        lock(&r).parses += 1;
        if let Some(intent) = &intent {
            return Ok(intent.clone());
        }
        answer.map(|kind| {
            let mut intent = Intent::default();
            intent.kind = kind.map(str::to_owned);
            intent
        })
    });

    let mut db = MockDb::new();
    let r = Arc::clone(&rec);
    db.expect_tx().returning(move || {
        let mut tx = MockTx::new();
        let rc = Arc::clone(&r);
        tx.expect_commit().returning(move || {
            lock(&rc).commits += 1;
            Ok(())
        });
        Ok(Box::new(tx) as Box<dyn Tx>)
    });

    let mut outbox = MockOutbox::new();
    let r = Arc::clone(&rec);
    let enqueue = setup.enqueue;
    outbox.expect_enqueue().returning(move |_, kind, payload| {
        lock(&r).enqueues.push((kind, payload));
        enqueue
            .map(|()| OutboxId::new(1))
            .map_err(|c| Error::new(c, "fake enqueue"))
    });

    let mut notify = MockNotify::new();
    let r = Arc::clone(&rec);
    let note = setup.note;
    notify.expect_group_note().returning(move |code| {
        lock(&r).notes.push(code);
        Ok(note.to_owned())
    });

    let apply = FakeApply {
        rec: Arc::clone(&rec),
        mode: setup.apply,
        gate: Arc::clone(&gate),
    };
    let flow = InboundFlow::new(
        Arc::new(idem),
        Arc::new(parse),
        Arc::new(db),
        Arc::new(outbox),
        Arc::new(notify),
        Arc::new(clock.clone()),
        Arc::new(apply),
    );
    let flow = match cut {
        Some(cut) => flow.with_qty_cut(
            Arc::new(FakeLookup {
                rec: Arc::clone(&rec),
                lookup: cut.lookup,
            }),
            Arc::new(mock_m38(&rec, cut.open, cut.confirm)),
        ),
        None => flow,
    };
    let flow = match ai {
        Some(ai) => {
            let (adapter, codec) = ai.ports(&rec);
            flow.with_ai(adapter, codec)
        }
        None => flow,
    };
    let flow = match asks {
        Some(asks) => {
            let (asks, lookup) = asks.ports(&rec);
            flow.with_asks(asks, lookup)
        }
        None => flow,
    };
    let flow = match setup.limit {
        Some(limit) => flow.with_task_limit(limit),
        None => flow,
    };
    Harness {
        flow: Arc::new(flow),
        rec,
        clock,
        gate,
    }
}

fn msg(id: &str, text: Option<&str>) -> WaInbound {
    let mut m = WaInbound::new(id, CHAT, SENDER, UtcTime::from_unix_micros(0), false);
    m.text = text.map(str::to_owned);
    m
}

/// Lets every spawned task run until it waits on something.
async fn settle() {
    for _ in 0..200 {
        tokio::task::yield_now().await;
    }
}

fn no_react(rec: &Rec) {
    assert!(
        rec.enqueues.iter().all(|(k, _)| *k != OutboxKind::WaReact),
        "M24 never enqueues a reaction itself: {:?}",
        rec.enqueues
    );
}

async fn eyes_for(setup: Setup, text: Option<&str>) -> (InboundAck, usize) {
    let h = harness(setup);
    let ack = h.flow.inbound(msg("m1", text), 20, BUDGET).await;
    settle().await;
    let rec = lock(&h.rec);
    no_react(&rec);
    (
        ack.map_err(|e| e.code).unwrap_or_else(|c| panic!("{c}")),
        rec.parses,
    )
}

#[tokio::test]
async fn at_fr_61_a_inbound_flow_eyes_only_for_deals() {
    for kind in ["trade", "fix", "cancel"] {
        let (ack, parses) = eyes_for(Setup::kind(Some(kind)), Some("s 1 kg ram 150")).await;
        assert_eq!(ack, InboundAck::Accepted { eyes: true }, "kind {kind}");
        assert_eq!(parses, 1);
    }
    for kind in [Some("chat"), None] {
        let (ack, parses) = eyes_for(Setup::kind(kind), Some("good morning")).await;
        assert_eq!(ack, InboundAck::Accepted { eyes: false }, "kind {kind:?}");
        assert_eq!(parses, 1);
    }
    for text in [None, Some("")] {
        let (ack, parses) = eyes_for(Setup::kind(Some("trade")), text).await;
        assert_eq!(ack, InboundAck::Accepted { eyes: false }, "text {text:?}");
        assert_eq!(parses, 0, "parse is not called for text {text:?}");
    }
    for err in [
        ParseErr::Unknown,
        ParseErr::Ambiguous("mcx", "net"),
        ParseErr::WrongGroup,
    ] {
        let mut setup = Setup::kind(None);
        setup.parse = Err(err);
        let (ack, parses) = eyes_for(setup, Some("s 1 kg ram")).await;
        assert_eq!(ack, InboundAck::Accepted { eyes: false }, "{err:?}");
        assert_eq!(parses, 1);
    }
}

#[tokio::test]
async fn at_fr_110_a_inbound_flow_thumbs_up_only_inside_apply() {
    // Applied deal: one apply call carrying the 👍 for the original message.
    let h = harness(Setup::kind(Some("trade")));
    let ack = h
        .flow
        .inbound(msg("m-deal", Some("s 1 kg ram 150")), 20, BUDGET)
        .await;
    assert_eq!(ack, Ok(InboundAck::Accepted { eyes: true }));
    settle().await;
    {
        let rec = lock(&h.rec);
        assert_eq!(rec.applies.len(), 1);
        let call = &rec.applies[0];
        assert_eq!(call.kind.as_deref(), Some("trade"));
        assert_eq!(call.key, "m-deal");
        assert_eq!(call.attempt_id, 1);
        assert_eq!(call.ctx.source, Source::Wa);
        assert_eq!(call.ctx.actor, SENDER);
        assert_eq!(call.ctx.msg_id.as_deref(), Some("m-deal"));
        assert_eq!(call.react.kind, OutboxKind::WaReact);
        assert_eq!(call.react.chat_jid, CHAT);
        assert_eq!(call.react.msg_id, "m-deal");
        assert_eq!(call.react.emoji, "👍");
        assert!(call.react.payload().contains("👍"));
        assert!(call.react.payload().contains("m-deal"));
        no_react(&rec);
        assert!(rec.enqueues.is_empty());
        assert!(
            rec.finishes.is_empty(),
            "the apply itself marks the claim DONE"
        );
    }

    // Failed apply, lost lease, deadline cancel and chat: no reaction anywhere.
    for setup in [
        Setup {
            apply: ApplyMode::Fail(ErrorCode::Validation),
            ..Setup::kind(Some("fix"))
        },
        Setup {
            apply: ApplyMode::Fail(ErrorCode::ClaimLeaseLost),
            ..Setup::kind(Some("cancel"))
        },
        Setup {
            apply: ApplyMode::Pending,
            ..Setup::kind(Some("trade"))
        },
        Setup::kind(Some("chat")),
    ] {
        let h = harness(setup);
        let ack = h.flow.inbound(msg("m2", Some("text")), 20, BUDGET).await;
        assert!(matches!(ack, Ok(InboundAck::Accepted { .. })));
        settle().await;
        h.clock.advance(TASK_DEADLINE);
        settle().await;
        no_react(&lock(&h.rec));
    }
}

#[tokio::test]
async fn at_nfr_1_a_inbound_flow_acks_before_task_and_cancels_at_deadline() {
    // Deadline guard: elapsed == budget and elapsed > budget, no claim.
    for elapsed in [BUDGET, BUDGET + 1] {
        let h = harness(Setup::kind(Some("trade")));
        let got = h
            .flow
            .inbound(msg("late", Some("s 1")), elapsed, BUDGET)
            .await;
        assert_eq!(got.map_err(|e| e.code), Err(ErrorCode::Deadline));
        assert!(lock(&h.rec).claims.is_empty());
    }

    // t0 = monotonic - elapsed, saturating at zero.
    let h = harness(Setup::kind(Some("chat")));
    let _ = h.flow.inbound(msg("t0", Some("hi")), 250, BUDGET).await;
    assert_eq!(
        lock(&h.rec).claims[0],
        (
            "t0".to_owned(),
            Mono::from_duration(Duration::from_millis(9_750))
        )
    );
    let h = harness(Setup::kind(Some("chat")));
    let _ = h
        .flow
        .inbound(msg("t0-sat", Some("hi")), 15_000, 20_000)
        .await;
    assert_eq!(
        lock(&h.rec).claims[0].1,
        Mono::from_duration(Duration::ZERO)
    );

    // The ack comes back while the apply is still pending.
    let h = harness(Setup {
        apply: ApplyMode::Pending,
        ..Setup::kind(Some("trade"))
    });
    for i in 0..64 {
        let ack = h
            .flow
            .inbound(msg(&format!("p{i}"), Some("s 1")), 20, BUDGET)
            .await;
        assert_eq!(ack, Ok(InboundAck::Accepted { eyes: true }));
    }
    settle().await;
    assert_eq!(lock(&h.rec).applies.len(), 64, "all 64 tasks are running");
    let full = h.flow.inbound(msg("p64", Some("s 1")), 20, BUDGET).await;
    assert_eq!(full.map_err(|e| e.code), Err(ErrorCode::Busy));

    // Just before t0 + 57.85 s nothing is cancelled yet.
    h.clock.advance(TASK_DEADLINE - Duration::from_millis(21));
    settle().await;
    let still = h.flow.inbound(msg("p65", Some("s 1")), 20, BUDGET).await;
    assert_eq!(still.map_err(|e| e.code), Err(ErrorCode::Busy));

    // Past the deadline every pending task is dropped and its slot freed.
    h.clock.advance(Duration::from_millis(1));
    settle().await;
    {
        let rec = lock(&h.rec);
        assert!(rec.finishes.is_empty());
        assert!(rec.enqueues.is_empty());
        assert_eq!(rec.commits, 0);
    }
    let after = h.flow.inbound(msg("p66", Some("s 1")), 20, BUDGET).await;
    assert_eq!(after, Ok(InboundAck::Accepted { eyes: true }));
}

#[tokio::test]
async fn inbound_flow_implements_port_against_mock() {
    let mut stored = StoredResult::default();
    stored.http_status = Some(200);
    stored.result = Some("{\"trade_id\":7}".to_owned());
    let h = harness(Setup {
        claim: Ok(Claim::Done(stored.clone())),
        ..Setup::kind(Some("trade"))
    });
    let flow: Arc<dyn WaFlow> = Arc::clone(&h.flow);
    let ack = flow
        .inbound(msg("done", Some("s 1 kg ram 150")), 20, BUDGET)
        .await;
    assert_eq!(ack, Ok(InboundAck::Replay(stored)));
    settle().await;
    let rec = lock(&h.rec);
    assert_eq!(rec.claims.len(), 1);
    assert_eq!(rec.parses, 0);
    assert!(rec.applies.is_empty());
    assert!(rec.finishes.is_empty());
    assert!(rec.enqueues.is_empty());
}

fn zero_writes(rec: &Rec) {
    assert!(rec.enqueues.is_empty(), "enqueue: {:?}", rec.enqueues);
    assert!(rec.finishes.is_empty(), "finish: {:?}", rec.finishes);
    assert_eq!(rec.commits, 0);
    assert!(rec.applies.is_empty());
}

#[tokio::test]
async fn inbound_flow_errors_typed_zero_writes() {
    for code in [ErrorCode::Busy, ErrorCode::QuorumLost, ErrorCode::Held] {
        let h = harness(Setup {
            claim: Err(code),
            ..Setup::kind(Some("trade"))
        });
        let got = h.flow.inbound(msg("e", Some("s 1")), 20, BUDGET).await;
        assert_eq!(got.map_err(|e| e.code), Err(code));
        settle().await;
        let rec = lock(&h.rec);
        assert_eq!(rec.parses, 0);
        zero_writes(&rec);
    }

    let h = harness(Setup::kind(Some("trade")));
    let got = h.flow.inbound(msg("e", Some("s 1")), BUDGET, BUDGET).await;
    assert_eq!(got.map_err(|e| e.code), Err(ErrorCode::Deadline));
    settle().await;
    {
        let rec = lock(&h.rec);
        assert!(rec.claims.is_empty());
        assert_eq!(rec.parses, 0);
        zero_writes(&rec);
    }

    // 64 pending tasks, then a 65th distinct message: BUSY and nothing more.
    let h = harness(Setup {
        apply: ApplyMode::Pending,
        ..Setup::kind(Some("trade"))
    });
    for i in 0..64 {
        let ack = h
            .flow
            .inbound(msg(&format!("b{i}"), Some("s 1")), 20, BUDGET)
            .await;
        assert!(ack.is_ok());
    }
    settle().await;
    let before = {
        let rec = lock(&h.rec);
        (rec.claims.len(), rec.applies.len())
    };
    assert_eq!(before, (64, 64));
    let got = h.flow.inbound(msg("b64", Some("s 1")), 20, BUDGET).await;
    assert_eq!(got.map_err(|e| e.code), Err(ErrorCode::Busy));
    settle().await;
    let rec = lock(&h.rec);
    assert_eq!((rec.claims.len(), rec.applies.len()), before);
    assert!(rec.enqueues.is_empty());
    assert!(rec.finishes.is_empty());
    assert_eq!(rec.commits, 0);
}

#[tokio::test]
async fn shared_task_limit_full_is_busy_with_no_claim_until_a_permit_frees() {
    // #967: the test holds every permit of the limit the flow shares.
    let limit = TaskLimit::new();
    let mut held: Vec<_> = (0..MAX_TASKS).map(|_| limit.try_reserve()).collect();
    assert!(held.iter().all(Option::is_some));
    assert!(
        limit.try_reserve().is_none(),
        "all {MAX_TASKS} slots are held"
    );
    let h = harness(Setup {
        limit: Some(limit.clone()),
        ..Setup::kind(Some("trade"))
    });
    let got = h.flow.inbound(msg("s0", Some("s 1")), 20, BUDGET).await;
    assert_eq!(got.map_err(|e| e.code), Err(ErrorCode::Busy));
    settle().await;
    {
        let rec = lock(&h.rec);
        assert!(rec.claims.is_empty());
        assert_eq!(rec.parses, 0);
        zero_writes(&rec);
    }

    // One permit given back: the same flow admits the next message.
    drop(held.pop());
    let ack = h.flow.inbound(msg("s1", Some("s 1")), 20, BUDGET).await;
    assert_eq!(ack, Ok(InboundAck::Accepted { eyes: true }));
    settle().await;
    {
        let rec = lock(&h.rec);
        assert_eq!(rec.claims.len(), 1);
        assert_eq!(rec.claims[0].0, "s1");
        assert_eq!(rec.applies.len(), 1);
    }

    // The finished task gave its permit back to the shared limit.
    assert!(limit.try_reserve().is_some());
}

#[tokio::test]
async fn inbound_flow_one_task_per_message() {
    let h = harness(Setup {
        apply: ApplyMode::Gate,
        ..Setup::kind(Some("trade"))
    });
    let first = h.flow.inbound(msg("dup", Some("s 1")), 20, BUDGET).await;
    settle().await;
    let second = h.flow.inbound(msg("dup", Some("s 1")), 40, BUDGET).await;
    assert_eq!(first, Ok(InboundAck::Accepted { eyes: true }));
    assert_eq!(second, first);
    settle().await;
    h.gate.notify_waiters();
    settle().await;
    let rec = lock(&h.rec);
    assert_eq!(rec.applies.len(), 1);
    no_react(&rec);
}

#[tokio::test]
async fn inbound_flow_apply_error_becomes_group_note() {
    let note = "Could not save that. Please check and resend.";
    let h = harness(Setup {
        apply: ApplyMode::Fail(ErrorCode::Validation),
        ..Setup::kind(Some("trade"))
    });
    let ack = h
        .flow
        .inbound(msg("bad", Some("s 1 kg ram")), 20, BUDGET)
        .await;
    assert_eq!(ack, Ok(InboundAck::Accepted { eyes: true }));
    settle().await;
    {
        let rec = lock(&h.rec);
        assert_eq!(rec.notes, vec![ErrorCode::Validation]);
        assert_eq!(rec.enqueues.len(), 1);
        let (kind, payload) = &rec.enqueues[0];
        assert_eq!(*kind, OutboxKind::WaReply);
        assert!(payload.contains(note), "{payload}");
        assert!(payload.contains("bad"), "{payload}");
        assert!(payload.contains(CHAT), "{payload}");
        assert!(!payload.contains("VALIDATION"), "{payload}");
        let mut status = StoredResult::default();
        status.http_status = Some(422);
        assert_eq!(rec.finishes, vec![("bad".to_owned(), 1, status)]);
        assert_eq!(rec.commits, 1);
    }

    let h = harness(Setup {
        apply: ApplyMode::Fail(ErrorCode::ClaimLeaseLost),
        ..Setup::kind(Some("trade"))
    });
    let _ = h.flow.inbound(msg("lost", Some("s 1")), 20, BUDGET).await;
    settle().await;
    let rec = lock(&h.rec);
    assert_eq!(rec.applies.len(), 1);
    assert!(rec.notes.is_empty());
    assert!(rec.enqueues.is_empty());
    assert!(rec.finishes.is_empty());
    assert_eq!(rec.commits, 0);
}

#[tokio::test]
async fn inbound_flow_apply_error_status_follows_code() {
    let h = harness(Setup {
        apply: ApplyMode::Fail(ErrorCode::QuorumLost),
        ..Setup::kind(Some("trade"))
    });
    let _ = h.flow.inbound(msg("q", Some("s 1")), 20, BUDGET).await;
    settle().await;
    let rec = lock(&h.rec);
    assert_eq!(rec.finishes.len(), 1);
    assert_eq!(rec.finishes[0].2.http_status, Some(503));
    assert_eq!(rec.commits, 1);
}

#[tokio::test]
async fn inbound_flow_chat_closes_claim() {
    let h = harness(Setup {
        claim: Ok(in_progress(3)),
        ..Setup::kind(Some("chat"))
    });
    let ack = h
        .flow
        .inbound(msg("chat-1", Some("good morning")), 20, BUDGET)
        .await;
    assert_eq!(ack, Ok(InboundAck::Accepted { eyes: false }));
    settle().await;
    let rec = lock(&h.rec);
    let mut ok = StoredResult::default();
    ok.http_status = Some(200);
    assert_eq!(rec.finishes, vec![("chat-1".to_owned(), 3, ok)]);
    assert_eq!(rec.commits, 1);
    assert!(rec.enqueues.is_empty());
    assert!(rec.applies.is_empty());
}

#[tokio::test]
async fn inbound_flow_chat_lease_lost_rolls_back() {
    let h = harness(Setup {
        finish: Err(ErrorCode::ClaimLeaseLost),
        ..Setup::kind(Some("chat"))
    });
    let _ = h.flow.inbound(msg("chat-2", Some("hi")), 20, BUDGET).await;
    settle().await;
    let rec = lock(&h.rec);
    assert_eq!(rec.finishes.len(), 1);
    assert_eq!(rec.commits, 0);
    assert!(rec.enqueues.is_empty());
}

// ---------------------------------------------------------------- CR-165 qty cut and answer

/// Sender X: the member who posts the cut.
const X: &str = "919800000101@s.whatsapp.net";
/// Member Y: answers the `settle_prem` ask.
const Y: &str = "919800000102@s.whatsapp.net";
/// The message id of the bot's ask question in the group.
const ASKMSG: &str = "ASKMSG";
const CUT_TEXT: &str = "T-0012 cut 35 kg, squared off mcx 152439";

/// How the fake lookup answers.
#[derive(Clone, Copy)]
enum Lookup {
    /// `T-0012` is trade 12 at version 3 in `kg`; (CHAT, `ASKMSG`) is ask 7; anything else `None`.
    Known,
    /// Every call fails with this code.
    Fail(ErrorCode),
}

struct FakeLookup {
    rec: Arc<Mutex<Rec>>,
    lookup: Lookup,
}

impl QtyCutLookup for FakeLookup {
    fn trade_by_ref<'a>(&'a self, reference: &'a str) -> LookupFuture<'a, Option<CutTrade>> {
        lock(&self.rec).refs.push(reference.to_owned());
        let lookup = self.lookup;
        let known = reference.eq_ignore_ascii_case("T-0012");
        Box::pin(async move {
            match lookup {
                Lookup::Fail(code) => Err(Error::new(code, "fake lookup")),
                Lookup::Known => Ok(known.then(|| CutTrade {
                    id: TradeId::new(12),
                    version: Version::new(3),
                    base_unit: "kg".to_owned(),
                })),
            }
        })
    }

    fn settle_ask_for_reply<'a>(
        &'a self,
        chat_jid: &'a str,
        reply_to_msg_id: &'a str,
    ) -> LookupFuture<'a, Option<AskId>> {
        lock(&self.rec)
            .replies
            .push((chat_jid.to_owned(), reply_to_msg_id.to_owned()));
        let lookup = self.lookup;
        let known = chat_jid == CHAT && reply_to_msg_id == ASKMSG;
        Box::pin(async move {
            match lookup {
                Lookup::Fail(code) => Err(Error::new(code, "fake lookup")),
                Lookup::Known => Ok(known.then(|| AskId::new(7))),
            }
        })
    }
}

/// `with_qty_cut` inputs: the lookup and what the mock M38 answers.
struct CutSetup {
    lookup: Lookup,
    open: Result<(), Error>,
    confirm: Result<(), Error>,
}

impl CutSetup {
    fn ok() -> CutSetup {
        CutSetup {
            lookup: Lookup::Known,
            open: Ok(()),
            confirm: Ok(()),
        }
    }
}

/// M38 recording every call into `rec`; `open` and `confirm` say how each answers.
fn mock_m38(
    rec: &Arc<Mutex<Rec>>,
    open: Result<(), Error>,
    confirm: Result<(), Error>,
) -> MockSettleService {
    let mut m = MockSettleService::new();
    let r = Arc::clone(rec);
    m.expect_qty_cut()
        .returning(move |ctx, trade, expected, cut| {
            lock(&r).cuts.push((ctx.clone(), trade, expected, cut));
            open.clone().map(|()| AskRef::new(AskId::new(7), "Q-007"))
        });
    let r = Arc::clone(rec);
    m.expect_confirm().returning(move |ctx, ask, answer| {
        lock(&r).confirms.push((ctx.clone(), ask, answer));
        confirm.clone().map(|()| (settlement(ask), None))
    });
    m
}

fn settlement(ask: AskId) -> Settlement {
    let at = UtcTime::from_unix_micros(0);
    Settlement {
        id: SettlementId::new(1),
        trade_id: TradeId::new(12),
        ask_id: ask,
        cut_msg_id: None,
        qty: Qty::from_e4(350_000),
        sell_net: Money::from_paise(0),
        buyback_net: Money::from_paise(0),
        diff_per_kg: Money::from_paise(0),
        sqoff_mcx: Money::from_paise(15_243_900),
        amount_rupee: 0,
        trade_version: Version::new(3),
        settle_dup_key: Vec::new(),
        dup_ord: 0,
        today_ist: IstDate::from_utc(at),
        at,
    }
}

/// A parsed `qty_cut`; a missing qty or MCX is named in `unsure_fields`, as the parser does.
fn cut_intent(qty_e4: Option<i64>, unit: &str, mcx_paise: Option<i64>) -> Intent {
    let mut intent = Intent::default();
    intent.kind = Some("qty_cut".to_owned());
    intent.qty = qty_e4.map(Qty::from_e4);
    intent.unit = qty_e4.map(|_| unit.to_owned());
    intent.mcx = mcx_paise.map(Money::from_paise);
    if qty_e4.is_none() {
        intent.unsure_fields.push("qty".to_owned());
    }
    if mcx_paise.is_none() {
        intent.unsure_fields.push("mcx".to_owned());
    }
    intent
}

fn cut_35kg() -> Intent {
    cut_intent(Some(350_000), "kg", Some(15_243_900))
}

/// `text` from `sender` in CHAT, replying to `reply_to`.
fn wa(id: &str, text: &str, sender: &str, reply_to: Option<&str>) -> WaInbound {
    let mut m = WaInbound::new(id, CHAT, sender, UtcTime::from_unix_micros(0), false);
    m.text = Some(text.to_owned());
    m.reply_to_msg_id = reply_to.map(str::to_owned);
    m
}

fn finished(id: &str, status: u16) -> Vec<(String, i32, StoredResult)> {
    let mut result = StoredResult::default();
    result.http_status = Some(status);
    vec![(id.to_owned(), 1, result)]
}

/// One message through a fresh flow; the record once its task has run.
async fn run_one(
    setup: Setup,
    intent: Option<Intent>,
    cut: Option<CutSetup>,
    m: WaInbound,
) -> (InboundAck, Arc<Mutex<Rec>>) {
    let h = build(setup, intent, cut);
    let ack = h.flow.inbound(m, 20, BUDGET).await;
    settle().await;
    (
        ack.map_err(|e| e.code).unwrap_or_else(|c| panic!("{c}")),
        h.rec,
    )
}

/// The claim closed once with `status`, one `WaReply` note for `code`, nothing else written.
fn only_note(rec: &Rec, id: &str, code: ErrorCode, status: u16) {
    assert_eq!(rec.notes, vec![code]);
    assert_eq!(rec.enqueues.len(), 1, "{:?}", rec.enqueues);
    let (kind, payload) = &rec.enqueues[0];
    assert_eq!(*kind, OutboxKind::WaReply);
    assert!(payload.contains(id), "{payload}");
    assert_eq!(rec.finishes, finished(id, status));
    assert_eq!(rec.commits, 1);
    assert!(rec.confirms.is_empty());
    assert!(rec.applies.is_empty());
}

/// Closed once with 200, no reply, no note, no M38 call.
fn only_chat_close(rec: &Rec, id: &str) {
    assert_eq!(rec.finishes, finished(id, 200));
    assert_eq!(rec.commits, 1);
    assert!(rec.enqueues.is_empty(), "{:?}", rec.enqueues);
    assert!(rec.notes.is_empty());
    assert!(rec.cuts.is_empty());
    assert!(rec.confirms.is_empty());
    assert!(rec.applies.is_empty());
}

/// AC1: a WA cut opens one ask through M38 with X as the actor; no 👀, one close 200, no reply.
#[tokio::test]
async fn cr165_cut_opens_one_ask() {
    let (ack, rec) = run_one(
        Setup::kind(None),
        Some(cut_35kg()),
        Some(CutSetup::ok()),
        wa("m-cut", CUT_TEXT, X, None),
    )
    .await;
    assert_eq!(ack, InboundAck::Accepted { eyes: false });
    let rec = lock(&rec);
    assert_eq!(rec.refs, vec!["T-0012".to_owned()]);
    assert_eq!(rec.cuts.len(), 1);
    let (ctx, trade, expected, cut) = &rec.cuts[0];
    assert_eq!(*trade, TradeId::new(12));
    assert_eq!(*expected, Some(Version::new(3)));
    assert_eq!(cut.qty, Qty::from_e4(350_000));
    assert_eq!(cut.sqoff_mcx_paise, Money::from_paise(15_243_900));
    assert_eq!(ctx.source, Source::Wa);
    assert_eq!(ctx.actor, X);
    assert_eq!(ctx.msg_id.as_deref(), Some("m-cut"));
    assert_eq!(rec.finishes, finished("m-cut", 200));
    assert_eq!(rec.commits, 1);
    assert!(rec.enqueues.is_empty());
    assert!(rec.confirms.is_empty());
    assert!(rec.applies.is_empty());
}

/// A cut in grams is passed in the trade's kg; one that is not a whole 1e-4 kg is refused.
#[tokio::test]
async fn cr165_cut_converts_grams_to_the_base_unit() {
    let (_, rec) = run_one(
        Setup::kind(None),
        Some(cut_intent(Some(350_000_000), "g", Some(15_243_900))),
        Some(CutSetup::ok()),
        wa("m-g", "t-0012 cut 35000 g, mcx 152439", X, None),
    )
    .await;
    {
        let rec = lock(&rec);
        assert_eq!(rec.cuts.len(), 1);
        assert_eq!(rec.cuts[0].3.qty, Qty::from_e4(350_000));
        assert_eq!(rec.finishes, finished("m-g", 200));
    }

    for (qty, unit) in [(1, "g"), (350_000, "peti")] {
        let (_, rec) = run_one(
            Setup::kind(None),
            Some(cut_intent(Some(qty), unit, Some(15_243_900))),
            Some(CutSetup::ok()),
            wa("m-unit", CUT_TEXT, X, None),
        )
        .await;
        let rec = lock(&rec);
        assert!(rec.cuts.is_empty(), "{qty} {unit}");
        only_note(&rec, "m-unit", ErrorCode::Validation, 422);
    }
}

/// AC2: an unresolvable cut calls no M38 open (or one that fails) and answers with the note.
#[tokio::test]
async fn cr165_unresolvable_cut_writes_only_the_note() {
    // Unknown ref: NotFound, 404.
    let (ack, rec) = run_one(
        Setup::kind(None),
        Some(cut_35kg()),
        Some(CutSetup::ok()),
        wa(
            "m-unknown",
            "T-9999 cut 35 kg, squared off mcx 152439",
            X,
            None,
        ),
    )
    .await;
    assert_eq!(ack, InboundAck::Accepted { eyes: false });
    {
        let rec = lock(&rec);
        assert_eq!(rec.refs, vec!["T-9999".to_owned()]);
        assert!(rec.cuts.is_empty());
        only_note(&rec, "m-unknown", ErrorCode::NotFound, 404);
    }

    // Qty unsure, MCX unsure, or two refs: Validation, 422, no lookup.
    for (text, intent) in [
        ("T-0012 cut kg", cut_intent(None, "kg", Some(15_243_900))),
        ("T-0012 cut 35 kg", cut_intent(Some(350_000), "kg", None)),
        ("T-0012 T-0013 cut 35 kg, mcx 152439", cut_35kg()),
    ] {
        let (_, rec) = run_one(
            Setup::kind(None),
            Some(intent),
            Some(CutSetup::ok()),
            wa("m-unsure", text, X, None),
        )
        .await;
        let rec = lock(&rec);
        assert!(rec.refs.is_empty(), "{text}");
        assert!(rec.cuts.is_empty(), "{text}");
        only_note(&rec, "m-unsure", ErrorCode::Validation, 422);
    }

    // The same ref twice is one ref.
    let (_, rec) = run_one(
        Setup::kind(None),
        Some(cut_35kg()),
        Some(CutSetup::ok()),
        wa("m-twice", "T-0012 cut 35 kg mcx 152439 (t-0012)", X, None),
    )
    .await;
    assert_eq!(lock(&rec).cuts.len(), 1);

    // M38 refuses the open (qty above the open qty): one call, the Validation note, 422.
    let (_, rec) = run_one(
        Setup::kind(None),
        Some(cut_35kg()),
        Some(CutSetup {
            open: Err(Error::new(ErrorCode::Validation, "qty above open qty")),
            ..CutSetup::ok()
        }),
        wa("m-over", CUT_TEXT, X, None),
    )
    .await;
    {
        let rec = lock(&rec);
        assert_eq!(rec.cuts.len(), 1);
        only_note(&rec, "m-over", ErrorCode::Validation, 422);
    }

    // A lookup error: its code's note and status.
    let (_, rec) = run_one(
        Setup::kind(None),
        Some(cut_35kg()),
        Some(CutSetup {
            lookup: Lookup::Fail(ErrorCode::Busy),
            ..CutSetup::ok()
        }),
        wa("m-busy", CUT_TEXT, X, None),
    )
    .await;
    {
        let rec = lock(&rec);
        assert!(rec.cuts.is_empty());
        only_note(&rec, "m-busy", ErrorCode::Busy, 503);
    }

    // A lost lease is dropped: nothing written, no close.
    let (_, rec) = run_one(
        Setup::kind(None),
        Some(cut_35kg()),
        Some(CutSetup {
            open: Err(Error::new(ErrorCode::ClaimLeaseLost, "lost")),
            ..CutSetup::ok()
        }),
        wa("m-lost", CUT_TEXT, X, None),
    )
    .await;
    {
        let rec = lock(&rec);
        assert_eq!(rec.cuts.len(), 1);
        assert!(rec.notes.is_empty());
        assert!(rec.enqueues.is_empty());
        assert!(rec.finishes.is_empty());
        assert_eq!(rec.commits, 0);
    }

    // No ref in the text: chat.
    let (ack, rec) = run_one(
        Setup::kind(None),
        Some(cut_intent(None, "kg", None)),
        Some(CutSetup::ok()),
        wa("m-prices", "prices cut today", X, None),
    )
    .await;
    assert_eq!(ack, InboundAck::Accepted { eyes: false });
    let rec = lock(&rec);
    assert!(rec.refs.is_empty());
    only_chat_close(&rec, "m-prices");
}

/// AC3: Y's `300` in reply to the ask message goes to the M38 confirm as `30000` paise.
#[tokio::test]
async fn cr165_answer_routes_to_m38() {
    for parse in [Ok(None), Err(ParseErr::Unknown)] {
        let mut setup = Setup::kind(None);
        setup.parse = parse;
        let (ack, rec) = run_one(
            setup,
            None,
            Some(CutSetup::ok()),
            wa("m-ans", "300", Y, Some(ASKMSG)),
        )
        .await;
        assert_eq!(ack, InboundAck::Accepted { eyes: false });
        let rec = lock(&rec);
        assert_eq!(rec.replies, vec![(CHAT.to_owned(), ASKMSG.to_owned())]);
        assert_eq!(rec.confirms.len(), 1);
        let (ctx, ask, answer) = &rec.confirms[0];
        assert_eq!(*ask, AskId::new(7));
        assert_eq!(answer, "30000");
        assert_eq!(ctx.source, Source::Wa);
        assert_eq!(ctx.actor, Y);
        assert_eq!(ctx.msg_id.as_deref(), Some("m-ans"));
        assert!(rec.enqueues.is_empty(), "{:?}", rec.enqueues);
        assert!(rec.notes.is_empty());
        assert!(rec.cuts.is_empty());
        // The close after M38's own claim DONE (it covers the `Stored` path).
        assert_eq!(rec.finishes, finished("m-ans", 200));
    }

    // That close failing (the claim is already DONE) is ignored and rolls back.
    let (_, rec) = run_one(
        Setup {
            finish: Err(ErrorCode::ClaimLeaseLost),
            ..Setup::kind(None)
        },
        None,
        Some(CutSetup::ok()),
        wa("m-done", "₹ 300", Y, Some(ASKMSG)),
    )
    .await;
    let rec = lock(&rec);
    assert_eq!(rec.confirms.len(), 1);
    assert_eq!(rec.confirms[0].2, "30000");
    assert_eq!(rec.finishes.len(), 1);
    assert_eq!(rec.commits, 0);
    assert!(rec.enqueues.is_empty());
}

/// M38 confirm errors: a stale version that re-asked closes 200; a lost lease is dropped; any
/// other code is its note.
#[tokio::test]
async fn cr165_answer_errors() {
    let mut stale = Error::new(ErrorCode::VersionStale, "re-asked");
    stale.ask_id = Some(AskId::new(8));
    let (_, rec) = run_one(
        Setup::kind(None),
        None,
        Some(CutSetup {
            confirm: Err(stale),
            ..CutSetup::ok()
        }),
        wa("m-stale", "300", Y, Some(ASKMSG)),
    )
    .await;
    {
        let rec = lock(&rec);
        assert_eq!(rec.confirms.len(), 1);
        assert_eq!(rec.finishes, finished("m-stale", 200));
        assert!(rec.enqueues.is_empty());
        assert!(rec.notes.is_empty());
    }

    for (code, status) in [(ErrorCode::VersionStale, 409), (ErrorCode::Validation, 422)] {
        let (_, rec) = run_one(
            Setup::kind(None),
            None,
            Some(CutSetup {
                confirm: Err(Error::new(code, "confirm failed")),
                ..CutSetup::ok()
            }),
            wa("m-bad", "300", Y, Some(ASKMSG)),
        )
        .await;
        let rec = lock(&rec);
        assert_eq!(rec.notes, vec![code]);
        assert_eq!(rec.enqueues.len(), 1);
        assert_eq!(rec.finishes, finished("m-bad", status));
    }

    let (_, rec) = run_one(
        Setup::kind(None),
        None,
        Some(CutSetup {
            confirm: Err(Error::new(ErrorCode::ClaimLeaseLost, "lost")),
            ..CutSetup::ok()
        }),
        wa("m-lost", "300", Y, Some(ASKMSG)),
    )
    .await;
    let rec = lock(&rec);
    assert!(rec.notes.is_empty());
    assert!(rec.enqueues.is_empty());
    assert!(rec.finishes.is_empty());
}

/// AC4: a reply that is not a premium, or replies to no ask, is chat; a deal reply is a deal.
#[tokio::test]
async fn cr165_non_confirming_reply_writes_nothing() {
    for (text, reply_to) in [
        ("let me check with the party first", ASKMSG),
        ("300", "OTHERMSG"),
    ] {
        let (ack, rec) = run_one(
            Setup::kind(None),
            None,
            Some(CutSetup::ok()),
            wa("m-chat", text, Y, Some(reply_to)),
        )
        .await;
        assert_eq!(ack, InboundAck::Accepted { eyes: false });
        only_chat_close(&lock(&rec), "m-chat");
    }

    // A lookup error on a reply that is not a number never reaches the lookup.
    let (_, rec) = run_one(
        Setup::kind(None),
        None,
        Some(CutSetup {
            lookup: Lookup::Fail(ErrorCode::Busy),
            ..CutSetup::ok()
        }),
        wa("m-words", "ok sure", Y, Some(ASKMSG)),
    )
    .await;
    {
        let rec = lock(&rec);
        assert!(rec.replies.is_empty());
        only_chat_close(&rec, "m-words");
    }

    let (ack, rec) = run_one(
        Setup::kind(Some("trade")),
        None,
        Some(CutSetup::ok()),
        wa("m-deal", "s 1 kg ram 150", Y, Some(ASKMSG)),
    )
    .await;
    assert_eq!(ack, InboundAck::Accepted { eyes: true });
    let rec = lock(&rec);
    assert_eq!(rec.applies.len(), 1);
    assert!(rec.replies.is_empty());
    assert!(rec.confirms.is_empty());
}

/// AC5: without `with_qty_cut` a cut and a numeric reply are chat, as before CR-165.
#[tokio::test]
async fn cr165_without_qty_cut_nothing_changes() {
    let (ack, rec) = run_one(
        Setup::kind(None),
        Some(cut_35kg()),
        None,
        wa("m-cut", CUT_TEXT, X, None),
    )
    .await;
    assert_eq!(ack, InboundAck::Accepted { eyes: false });
    only_chat_close(&lock(&rec), "m-cut");

    let (ack, rec) = run_one(
        Setup::kind(None),
        None,
        None,
        wa("m-ans", "300", Y, Some(ASKMSG)),
    )
    .await;
    assert_eq!(ack, InboundAck::Accepted { eyes: false });
    only_chat_close(&lock(&rec), "m-ans");
}

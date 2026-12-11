//! U1.57 tests: `InboundFlow` (M24) over `toolaah-ports` mocks, a fake `ApplyDeal` and a fake clock.
// `Error` is >= 256 bytes by contract (04-lld/00-error-codes §1); the mock closures return it.
#![allow(clippy::result_large_err)]

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use toolaah_ports::{
    Claim, Clock, Error, ErrorCode, InboundAck, Intent, IstDate, MockDb, MockIdem, MockNotify,
    MockOutbox, MockTx, MockWaParse, Mono, OutboxKind, ParseErr, Source, StoredResult, Tx, UtcTime,
    WaFlow, WaInbound, WriteCtx,
};
use toolaah_types::OutboxId;
use toolaah_wa_flow::inbound_flow::{ApplyDeal, ApplyFuture, InboundFlow, Reaction};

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
        lock(&self.rec).applies.push(ApplyCall {
            kind: intent.kind,
            ctx,
            key: key.to_owned(),
            attempt_id,
            react,
        });
        let mode = self.mode;
        let gate = Arc::clone(&self.gate);
        Box::pin(async move {
            match mode {
                ApplyMode::Ok => Ok(()),
                ApplyMode::Fail(code) => Err(Error::new(code, "fake apply")),
                ApplyMode::Pending => std::future::pending().await,
                ApplyMode::Gate => {
                    gate.notified().await;
                    Ok(())
                }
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
}

impl Setup {
    fn kind(kind: Option<&'static str>) -> Setup {
        Setup {
            claim: Ok(in_progress(1)),
            parse: Ok(kind),
            apply: ApplyMode::Ok,
            finish: Ok(()),
            note: "Could not save that. Please check and resend.",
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
    let rec = Arc::new(Mutex::new(Rec::default()));
    let clock = TestClock::at(Duration::from_secs(10));
    let gate = Arc::new(tokio::sync::Notify::new());

    let mut idem = MockIdem::new();
    let r = Arc::clone(&rec);
    let claim = setup.claim.clone();
    idem.expect_claim().returning(move |key, t0| {
        lock(&r).claims.push((key.to_owned(), t0));
        claim.clone().map_err(|c| Error::new(c, "fake claim"))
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
    outbox.expect_enqueue().returning(move |_, kind, payload| {
        lock(&r).enqueues.push((kind, payload));
        Ok(OutboxId::new(1))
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

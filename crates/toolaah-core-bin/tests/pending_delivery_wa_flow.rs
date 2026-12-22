//! CR-203 (D-683) `wire::wa::ReportFlow`: the `WaFlow` in front of `InboundFlow` that routes a
//! pending-delivery command (any chat) and direct-message text to `WaReport`, claims through
//! `Idem`, acks `Accepted { eyes: false }` at once, and enqueues the reply messages with the claim
//! finish in one transaction. Everything else reaches the inner flow unchanged. All fakes: an
//! `IdemService` over the M03 `MemStore`, a recording `Db`/`Tx`/`Outbox`, a recording inner
//! `WaFlow` and the CR-073 `WaReport` fakes.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1); allowed here as in state.rs.
#![allow(clippy::result_large_err)]

mod common;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use common::{clock, eventually};
use serde_json::Value;
use tokio::sync::Semaphore;
use toolaah_clock::{Clock, FakeClock, Mono, UtcTime};
use toolaah_core_bin::wire::wa::{
    JidResolver, REFUSED_TEXT, RETRY_TEXT, ReportFlow, ReportNames, WaReport,
};
use toolaah_core_bin::wire::wa_flow::StampOutbox;
use toolaah_idem::idem::{ClaimState, IdemService, MemStore};
use toolaah_metrics::metrics::StampBook;
use toolaah_notify::pending_delivery::pending_delivery_help;
use toolaah_party::jid_lookup::{Denial, DenialAudit};
use toolaah_ports::{Db, Error, ErrorCode, InboundAck, Outbox, OutboxKind, Tx, WaFlow, WaInbound};
use toolaah_read::pending_delivery::{
    Entry, GroupRow, PendingDelivery, ReportAudit, ReportStore, ReportTx, StoreError,
};
use toolaah_types::OutboxId;
use toolaah_wa_flow::inbound_flow::{MAX_TASKS, TASK_DEADLINE};

const OWN: &str = "919876543210@s.whatsapp.net";
const OWN_NUMBER: &str = "919876543210";
const SHARED: &str = "919111111111@s.whatsapp.net";
const SHARED_NUMBER: &str = "919111111111";
const BULLION: &str = "120363000000000001@g.us";
const DELIVERY: &str = "120363000000000002@g.us";
const LKS: &str = "120363000000000009@g.us";

const PARTY_A: i64 = 1;
const PARTY_B: i64 = 2;
const NAME_A: &str = "Asha Silver Traders";
const NAME_B: &str = "Bala Gold House";
const SILVER: i64 = 10;

type Log = Arc<Mutex<Vec<String>>>;

fn logged(log: &Log) -> Vec<String> {
    log.lock().unwrap().clone()
}

/// Scripted report reads; `gate` (when set) holds `begin` until a permit is added.
#[derive(Clone, Default)]
struct Script {
    numbers: HashMap<String, Vec<i64>>,
    classes: HashMap<String, String>,
    timeout_on_rows: bool,
    gate: Option<Arc<Semaphore>>,
}

fn script() -> Script {
    let mut s = Script::default();
    s.numbers.insert(OWN_NUMBER.into(), vec![PARTY_A]);
    s.numbers
        .insert(SHARED_NUMBER.into(), vec![PARTY_A, PARTY_B]);
    s.classes.insert(LKS.into(), "lks_group".into());
    s
}

/// One party's buy silver rows: a date row, the working line, the section and the side grand.
fn rows(party: i64) -> Vec<GroupRow> {
    let row = |g: (bool, bool, bool), party_id, commodity_id, date: Option<&str>| GroupRow {
        g_party: g.0,
        g_date: g.1,
        g_commodity: g.2,
        party_id,
        side: "buy".into(),
        commodity_id,
        promised_date: date.map(str::to_owned),
        booked: 100_000,
        delivered: 40_000,
        netted: 0,
        pending: 60_000,
        incomplete_qty: 0,
        short_awaiting_decision: false,
    };
    vec![
        row(
            (false, false, false),
            Some(party),
            Some(SILVER),
            Some("2026-12-10"),
        ),
        row((false, true, false), Some(party), Some(SILVER), None),
        row((false, true, true), Some(party), None, None),
        row((true, true, true), None, None, None),
    ]
}

struct FakeTx {
    script: Script,
    log: Log,
}

impl ReportTx for FakeTx {
    async fn report_rows(&mut self, party_id: Option<i64>) -> Result<Vec<GroupRow>, StoreError> {
        self.log.lock().unwrap().push(format!("rows {party_id:?}"));
        if self.script.timeout_on_rows {
            return Err(StoreError::StatementTimeout);
        }
        Ok(match party_id {
            Some(p) => rows(p),
            None => [rows(PARTY_A), rows(PARTY_B)].concat(),
        })
    }

    async fn party_ids_for_number(&mut self, number: &str) -> Result<Vec<i64>, StoreError> {
        Ok(self.script.numbers.get(number).cloned().unwrap_or_default())
    }

    async fn dest_class(&mut self, chat_jid: &str) -> Result<Option<String>, StoreError> {
        Ok(self.script.classes.get(chat_jid).cloned())
    }

    async fn commit(self) -> Result<(), StoreError> {
        Ok(())
    }
}

struct FakeStore {
    script: Script,
    log: Log,
}

impl ReportStore for FakeStore {
    type Tx = FakeTx;

    async fn begin(&self) -> Result<FakeTx, StoreError> {
        self.log.lock().unwrap().push("begin".into());
        if let Some(gate) = &self.script.gate {
            gate.acquire().await.unwrap().forget();
        }
        Ok(FakeTx {
            script: self.script.clone(),
            log: self.log.clone(),
        })
    }
}

/// Records every 2027 and every 3007.
#[derive(Clone, Default)]
struct Audits {
    denied: Arc<Mutex<Vec<(String, String, Denial)>>>,
    failed: Arc<Mutex<Vec<(Entry, u16)>>>,
}

impl DenialAudit for Audits {
    async fn actor_denied(&self, sender_jid: &str, chat_jid: &str, denial: Denial) {
        self.denied
            .lock()
            .unwrap()
            .push((sender_jid.into(), chat_jid.into(), denial));
    }
}

impl ReportAudit for Audits {
    async fn report_failed(&self, entry: Entry, code_num: u16) {
        self.failed.lock().unwrap().push((entry, code_num));
    }
}

struct Names;

impl ReportNames for Names {
    async fn party_name(&self, party_id: i64) -> Result<String, Error> {
        match party_id {
            PARTY_A => Ok(NAME_A.into()),
            PARTY_B => Ok(NAME_B.into()),
            _ => Err(Error::new(ErrorCode::NotFound, "no party")),
        }
    }

    async fn commodity(&self, commodity_id: i64) -> Result<(String, String), Error> {
        match commodity_id {
            SILVER => Ok(("Silver".into(), "kg".into())),
            _ => Err(Error::new(ErrorCode::NotFound, "no commodity")),
        }
    }
}

/// `Db` whose txns log `tx` and `commit` into `log`.
struct RecDb {
    log: Log,
}

struct RecTx {
    log: Log,
}

#[async_trait]
impl Tx for RecTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.log.lock().unwrap().push("commit".into());
        Ok(())
    }
}

#[async_trait]
impl Db for RecDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        self.log.lock().unwrap().push("tx".into());
        Ok(Box::new(RecTx {
            log: self.log.clone(),
        }))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// `Outbox` that logs `enqueue <payload>` into the same `log` as [`RecDb`].
struct RecOutbox {
    log: Log,
}

#[async_trait]
impl Outbox for RecOutbox {
    async fn enqueue(
        &self,
        _tx: &mut Box<dyn Tx>,
        kind: OutboxKind,
        payload: String,
    ) -> Result<OutboxId, Error> {
        assert_eq!(kind, OutboxKind::WaReply);
        let mut log = self.log.lock().unwrap();
        log.push(format!("enqueue {payload}"));
        Ok(OutboxId::new(log.len() as i64))
    }
}

/// The inner flow: records each msg id and answers `Accepted { eyes: true }`.
#[derive(Default)]
struct Inner {
    seen: Mutex<Vec<String>>,
}

#[async_trait]
impl WaFlow for Inner {
    async fn inbound(
        &self,
        msg: WaInbound,
        _elapsed_ms: u32,
        _budget_ms: u32,
    ) -> Result<InboundAck, Error> {
        self.seen.lock().unwrap().push(msg.msg_id);
        Ok(InboundAck::Accepted { eyes: true })
    }
}

/// A `ReportFlow` over the fakes, with handles to what each one saw.
struct Rig {
    flow: ReportFlow<FakeStore, Audits, Audits, Names>,
    inner: Arc<Inner>,
    /// Report store calls.
    reports: Log,
    /// `tx`, `enqueue <payload>` and `commit`, in order.
    writes: Log,
    claims: Arc<MemStore>,
    audits: Audits,
    clock: Arc<FakeClock>,
}

fn rig(s: Script) -> Rig {
    rig_with(s, None)
}

/// As [`rig`]; with `book`, the outbox is a `StampOutbox` into it, as production wires it.
fn rig_with(s: Script, book: Option<Arc<StampBook>>) -> Rig {
    let reports = Log::default();
    let writes = Log::default();
    let audits = Audits::default();
    let clock = clock();
    let claims = Arc::new(MemStore::default());
    let inner = Arc::new(Inner::default());
    let shared = Arc::new(PendingDelivery::new(
        FakeStore {
            script: s,
            log: reports.clone(),
        },
        audits.clone(),
    ));
    let report = WaReport::new(shared, JidResolver::new(audits.clone()), Names);
    let mut outbox: Arc<dyn Outbox> = Arc::new(RecOutbox {
        log: writes.clone(),
    });
    if let Some(book) = book {
        outbox = Arc::new(StampOutbox::new(outbox, clock.clone(), book));
    }
    let flow = ReportFlow::new(
        inner.clone(),
        report,
        Arc::new(IdemService::new(clock.clone(), claims.clone())),
        Arc::new(RecDb {
            log: writes.clone(),
        }),
        outbox,
        clock.clone(),
    );
    Rig {
        flow,
        inner,
        reports,
        writes,
        claims,
        audits,
        clock,
    }
}

fn msg(id: &str, chat: &str, sender: &str, text: Option<&str>) -> WaInbound {
    let mut m = WaInbound::new(id, chat, sender, UtcTime::from_unix_micros(0), false);
    m.text = text.map(str::to_owned);
    m
}

impl Rig {
    async fn send(&self, m: WaInbound) -> InboundAck {
        self.flow.inbound(m, 10, 1000).await.unwrap()
    }

    /// Waits for the close txn's commit, then returns the enqueued texts after checking each
    /// payload is JSON with `chat_jid` = `chat`, `reply_to` = `msg_id` and a `text`.
    async fn replies(&self, msg_id: &str, chat: &str) -> Vec<String> {
        let writes = self.writes.clone();
        eventually(|| logged(&writes).iter().any(|w| w == "commit")).await;
        let log = logged(&self.writes);
        assert_eq!(log.first().map(String::as_str), Some("tx"), "{log:?}");
        assert_eq!(log.last().map(String::as_str), Some("commit"), "{log:?}");
        assert_eq!(log.iter().filter(|w| *w == "tx").count(), 1, "{log:?}");
        let texts = log
            .iter()
            .filter_map(|w| w.strip_prefix("enqueue "))
            .map(|p| {
                let v: Value = serde_json::from_str(p).expect("payload is JSON");
                assert_eq!(v["chat_jid"], chat, "{p}");
                assert_eq!(v["reply_to"], msg_id, "{p}");
                v["text"].as_str().expect("text is a string").to_owned()
            })
            .collect();
        let finished = self.claims.snapshot();
        assert_eq!(finished.len(), 1);
        assert_eq!(finished[0].key.as_str(), msg_id);
        assert_eq!(finished[0].state, ClaimState::Done);
        assert_eq!(
            finished[0].result.as_ref().and_then(|r| r.http_status),
            Some(200)
        );
        texts
    }

    fn inner_seen(&self) -> Vec<String> {
        self.inner.seen.lock().unwrap().clone()
    }
}

// Req. 10: each accepted token in a DM gets the report for the resolved party.

#[tokio::test]
async fn dm_each_token_enqueues_the_report_and_finishes_the_claim() {
    for text in [
        "pending delivery",
        "Pending-Delivery",
        "/pendingdelivery",
        " pending ",
    ] {
        let r = rig(script());
        let ack = r.send(msg("m-1", OWN, OWN, Some(text))).await;
        assert_eq!(ack, InboundAck::Accepted { eyes: false });
        let body = r.replies("m-1", OWN).await.join("\n");
        assert!(body.starts_with("Pending delivery"), "{text}: {body}");
        assert!(body.contains(NAME_A) && !body.contains(NAME_B), "{body}");
        assert!(logged(&r.reports).contains(&format!("rows Some({PARTY_A})")));
        assert!(r.inner_seen().is_empty());
    }
}

#[tokio::test]
async fn dm_free_text_is_one_help_message() {
    for text in ["hello, what is pending?", "pending delivery 2026-12-01"] {
        let r = rig(script());
        r.send(msg("m-2", OWN, OWN, Some(text))).await;
        assert_eq!(r.replies("m-2", OWN).await, vec![pending_delivery_help()]);
        assert!(logged(&r.reports).is_empty(), "{text}");
        assert!(r.inner_seen().is_empty());
    }
}

#[tokio::test]
async fn dm_refused_sender_gets_only_the_refusal() {
    let r = rig(script());
    r.send(msg("m-3", SHARED, SHARED, Some("pending"))).await;
    assert_eq!(
        r.replies("m-3", SHARED).await,
        vec![REFUSED_TEXT.to_owned()]
    );
    assert_eq!(r.audits.denied.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn dm_report_timeout_gets_only_the_retry_text() {
    let mut s = script();
    s.timeout_on_rows = true;
    let r = rig(s);
    r.send(msg("m-4", OWN, OWN, Some("pending"))).await;
    let reply = r.replies("m-4", OWN).await;
    assert_eq!(reply, vec![RETRY_TEXT.to_owned()]);
    assert!(reply[0].to_lowercase().contains("try"), "{}", reply[0]);
    assert_eq!(*r.audits.failed.lock().unwrap(), vec![(Entry::Wa, 3007)]);
}

#[tokio::test]
async fn same_msg_id_after_finish_is_replay_with_no_second_report() {
    let r = rig(script());
    r.send(msg("m-5", OWN, OWN, Some("pending"))).await;
    r.replies("m-5", OWN).await;
    let reports = logged(&r.reports);
    let writes = logged(&r.writes);
    let ack = r.send(msg("m-5", OWN, OWN, Some("pending"))).await;
    let InboundAck::Replay(stored) = ack else {
        panic!("expected a replay, got {ack:?}");
    };
    assert_eq!(stored.http_status, Some(200));
    tokio::task::yield_now().await;
    assert_eq!(logged(&r.reports), reports);
    assert_eq!(logged(&r.writes), writes);
}

#[tokio::test]
async fn ack_returns_while_the_report_is_still_blocked() {
    let gate = Arc::new(Semaphore::new(0));
    let mut s = script();
    s.gate = Some(gate.clone());
    let r = rig(s);
    let ack = r.send(msg("m-6", OWN, OWN, Some("pending"))).await;
    assert_eq!(ack, InboundAck::Accepted { eyes: false });
    let reports = r.reports.clone();
    eventually(|| logged(&reports).contains(&"begin".to_owned())).await;
    assert!(logged(&r.writes).is_empty(), "{:?}", logged(&r.writes));
    // A second delivery of the running message gets the same ack and no second report.
    let again = r.send(msg("m-6", OWN, OWN, Some("pending"))).await;
    assert_eq!(again, InboundAck::Accepted { eyes: false });
    gate.add_permits(1);
    let body = r.replies("m-6", OWN).await.join("\n");
    assert!(body.contains(NAME_A), "{body}");
    let begins = logged(&r.reports).iter().filter(|l| *l == "begin").count();
    assert_eq!(begins, 1);
}

#[tokio::test]
async fn report_command_in_bullion_and_lks_group_is_intercepted() {
    let r = rig(script());
    r.send(msg("m-7", BULLION, OWN, Some("pending delivery")))
        .await;
    let body = r.replies("m-7", BULLION).await.join("\n");
    assert!(body.contains(NAME_A) && !body.contains(NAME_B), "{body}");
    assert!(r.inner_seen().is_empty());

    // An unknown number in the LKS group sees every party.
    let r = rig(script());
    let stranger = "919222222222@s.whatsapp.net";
    r.send(msg("m-8", LKS, stranger, Some("pending"))).await;
    let body = r.replies("m-8", LKS).await.join("\n");
    assert!(body.contains(NAME_A) && body.contains(NAME_B), "{body}");
    assert!(r.inner_seen().is_empty());
}

/// `m` reaches the inner flow once with its ack returned as-is; no report, claim or write.
async fn passes_through(m: WaInbound) {
    let r = rig(script());
    let id = m.msg_id.clone();
    assert_eq!(r.send(m).await, InboundAck::Accepted { eyes: true });
    tokio::task::yield_now().await;
    assert_eq!(r.inner_seen(), vec![id]);
    assert!(logged(&r.reports).is_empty());
    assert!(logged(&r.writes).is_empty());
    assert!(r.claims.snapshot().is_empty());
}

#[tokio::test]
async fn deal_text_in_bullion_group_passes_through() {
    passes_through(msg("p-1", BULLION, OWN, Some("asha 30 kg buy 950"))).await;
}

#[tokio::test]
async fn text_in_delivery_group_passes_through() {
    passes_through(msg("p-2", DELIVERY, OWN, Some("delivered 2 peti asha"))).await;
}

#[tokio::test]
async fn media_in_dm_passes_through() {
    let mut m = msg("p-3", OWN, OWN, Some("pending"));
    m.media_ref = Some("media-1".into());
    passes_through(m).await;
}

#[tokio::test]
async fn empty_or_missing_text_in_dm_passes_through() {
    passes_through(msg("p-4", OWN, OWN, Some(""))).await;
    passes_through(msg("p-5", OWN, OWN, None)).await;
}

#[tokio::test]
async fn every_enqueued_payload_is_json_with_chat_reply_to_and_text() {
    let r = rig(script());
    let quoted = "919876543210@s.whatsapp.net";
    r.send(msg("m-\"9\"", quoted, OWN, Some("pending"))).await;
    let texts = r.replies("m-\"9\"", quoted).await;
    assert!(!texts.is_empty());
    assert!(texts.iter().all(|t| !t.is_empty()));
}

// Codex P2 (PR #961): the intercepted path keeps `InboundFlow`'s admission rules.

#[tokio::test]
async fn spent_budget_is_deadline_with_no_claim() {
    let r = rig(script());
    let err = r
        .flow
        .inbound(msg("b-1", OWN, OWN, Some("pending")), 1000, 1000)
        .await
        .unwrap_err();
    assert_eq!(err.code, ErrorCode::Deadline);
    assert!(r.claims.snapshot().is_empty());
    assert!(logged(&r.reports).is_empty());
    assert!(r.inner_seen().is_empty());
}

#[tokio::test]
async fn tasks_past_the_inbound_cap_are_busy_with_no_claim() {
    let gate = Arc::new(Semaphore::new(0));
    let mut s = script();
    s.gate = Some(gate.clone());
    let r = rig(s);
    for i in 0..MAX_TASKS {
        let ack = r
            .send(msg(&format!("c-{i}"), OWN, OWN, Some("pending")))
            .await;
        assert_eq!(ack, InboundAck::Accepted { eyes: false });
    }
    // Help text skips the report semaphore, so it must be capped here too.
    for text in ["pending", "hello"] {
        let err = r
            .flow
            .inbound(msg("c-full", OWN, OWN, Some(text)), 10, 1000)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Busy, "{text}");
    }
    assert_eq!(r.claims.snapshot().len(), MAX_TASKS);
    // A running message is still acked as before, with no second task.
    let again = r.send(msg("c-0", OWN, OWN, Some("pending"))).await;
    assert_eq!(again, InboundAck::Accepted { eyes: false });
    gate.add_permits(MAX_TASKS);
    let writes = r.writes.clone();
    eventually(|| logged(&writes).iter().filter(|w| *w == "commit").count() == MAX_TASKS).await;
    let ack = r.send(msg("c-next", OWN, OWN, Some("hello"))).await;
    assert_eq!(ack, InboundAck::Accepted { eyes: false });
}

#[tokio::test]
async fn task_deadline_cancels_the_report_with_no_write() {
    let gate = Arc::new(Semaphore::new(0));
    let mut s = script();
    s.gate = Some(gate.clone());
    let r = rig(s);
    r.send(msg("d-1", OWN, OWN, Some("pending"))).await;
    let reports = r.reports.clone();
    eventually(|| logged(&reports).contains(&"begin".to_owned())).await;
    // The report's own 3007 timeout is due too; without the deadline it would write the retry.
    r.clock.advance(TASK_DEADLINE);
    gate.add_permits(1);
    for _ in 0..100 {
        tokio::task::yield_now().await;
    }
    assert!(logged(&r.writes).is_empty(), "{:?}", logged(&r.writes));
    let claims = r.claims.snapshot();
    assert_eq!(claims.len(), 1);
    assert_ne!(claims[0].state, ClaimState::Done);
}

#[tokio::test]
async fn every_reply_is_stamped_for_the_latency_row() {
    let book = Arc::new(StampBook::new());
    let r = rig_with(script(), Some(book.clone()));
    r.send(msg("s-1", OWN, OWN, Some("pending"))).await;
    let replies = r.replies("s-1", OWN).await;
    assert!(!replies.is_empty());
    assert_eq!(book.len(), (0, replies.len(), 0));
    let first = OutboxId::new(2);
    book.wa_parsed(
        "s-1",
        Mono::from_duration(Duration::ZERO),
        r.clock.monotonic(),
        false,
    );
    let (reply, _) = book.take_reply(first, r.clock.monotonic()).unwrap();
    assert_eq!(reply.msg_id, "s-1");
}

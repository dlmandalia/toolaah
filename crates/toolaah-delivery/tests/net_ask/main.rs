//! U2.63 M18/M20 `net_ask` tests: the `net_fix` reply and the net `carry_settle` pick (FR-163;
//! 04-lld/12-delta-v061-txn2.md §2, §4; -api.md §1-§3, §6). Every test name starts with
//! `net_ask_`, so `cargo test -p toolaah-delivery -- net_ask` selects them all.
//!
//! The ports are fakes over one in-memory [`World`]: a transaction stages a copy, `commit` writes it
//! back, and dropping it rolls back. Every statement, port call, seam call and commit is recorded in
//! order. The three U2.64 seams are test doubles.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

mod fix;
mod paths;
mod pick;
mod unit;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use toolaah_delivery::net_ask::{
    ASK_SERIES_BUMP_SQL, ASK_SERIES_LOCK_SQL, ASK_SERIES_UPSERT_SQL, CURRENT_INVOICE_SQL,
    FIX_ASK_ANSWER_CAS_SQL, FIX_ASK_OPEN_READ_SQL, FIX_ASK_STORE_SQL, Fix, INVOICE_NO_CHUNK_SQL,
    INVOICE_NO_LEN_SQL, LOCK_TIMEOUT_SQL, MEMBER_NEXT_SQL, MSG_CLAIM_FENCE_SQL, NET_E4_SQL,
    NET_EXTRA_BILLED_CAS_SQL, NET_FIX_ASK_INSERT_SQL, NET_FIX_ASK_OUTBOX_SQL, NET_LINK_SQL,
    NET_LOCK_SQL, NET_PETIS_SQL, NET_W_SQL, NetAskError, NetAsks, NetBill, NetBillOutcome,
    NetFixReq, NetMember, NetMemberRates, NetPickKind, NetPickReq, NetRow, NetSettle,
    NetSettleOutcome, P_REM_SQL, PICK_ASK_ANSWER_CAS_SQL, PICK_NET_CAS_SQL, PickChannel,
    SEAM_OUTBOX_SQL, StepMode, TRADE_LOCK_SQL, TRADE_VERSION_SQL,
};
use toolaah_ports::{
    Claim, Db, Error, ErrorCode, Idem, Ledger, Mono, NewEvent, Param, Source, StoredResult, Tx,
    UtcTime, WriteCtx,
};
use toolaah_types::{AskId, CommodityId, EventSeq, IssuerId, Money, PartyId, Qty};

/// Runs a future that never waits; every fake future is ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

pub const NET: i64 = 7;
pub const OTHER_NET: i64 = 8;
pub const T1: i64 = 41;
pub const T2: i64 = 42;
pub const FIX_ASK: i64 = 11;
pub const PICK_ASK: i64 = 12;
pub const ROOT: i64 = 500;
pub const JID: &str = "120363000000000001@g.us";
pub const AT: UtcTime = UtcTime::from_unix_micros(1_764_000_000_000_000);
/// ₹1,52,000 MCX, ₹500 premium.
pub const FIX: Fix = (
    Money::from_paise(15_200_000),
    Money::from_paise(50_000),
    Money::from_paise(15_250_000),
);
pub const FIX_JSON: &str = r#"{"fix_mcx_p":15200000,"fix_prem_p":50000,"fix_rate_p":15250000}"#;

// Test-only statements the fakes run through the caller's `Tx`, so they stage and roll back with it
// and appear in the recorded order.
pub const FAKE_FINISH: &str = "fake: Idem::finish";
pub const FAKE_APPEND: &str = "fake: Ledger::append";
pub const FAKE_DOC: &str = "fake: bill doc FOR UPDATE";
pub const FAKE_INVOICE: &str = "fake: bill invoice FOR UPDATE";
pub const FAKE_LINE: &str = "fake: bill invoice_line insert";
pub const FAKE_SERIES: &str = "fake: note series lock";
pub const FAKE_NOTE: &str = "fake: note insert";
pub const FAKE_NOTE_NUMBER: &str = "fake: note_number insert";
pub const FAKE_SETTLE_CAS: &str = "fake: settle net CAS PD > ST";
pub const FAKE_STAMP: &str = "fake: settle N1 stamp";

/// One recorded call, in order.
#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)] // `Append` keeps the whole event for the assertions.
pub enum Call {
    Begin,
    Sql(&'static str, Vec<Param>),
    Commit,
    Claim(String),
    Bill { net_id: i64, fix: Fix },
    Settle { members: Vec<NetMember>, fix: Fix },
    Rates(usize),
    Append(NewEvent),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetState {
    pub status: &'static str,
    pub net_e4: i64,
    pub petis: i64,
    pub w_e4: i64,
    pub fix: Option<(i64, i64, i64)>,
    pub members: Vec<i64>,
    pub credits: i64,
    pub link: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskRow {
    pub id: i64,
    pub kind: &'static str,
    pub net_id: i64,
    pub state: &'static str,
    pub q_no: String,
    pub answer: Option<String>,
}

/// Committed (or, inside a transaction, staged) database state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct World {
    pub attempt_id: i64,
    /// Trade id → version.
    pub trades: BTreeMap<i64, i64>,
    pub net: Option<NetState>,
    /// The current invoice of the linked chain: (id, invoice_no).
    pub invoice: Option<(i64, String)>,
    pub asks: Vec<AskRow>,
    pub series_exists: bool,
    pub next_no: i64,
    pub outbox: Vec<String>,
    pub events: Vec<(String, String)>,
    pub done: HashMap<String, String>,
    pub lines: u32,
    pub notes: u32,
    pub stamps: u32,
}

impl World {
    /// Members T1 (version 3) and T2 (version 5) of net `NET` in `status`.
    fn with_net(status: &'static str, net_e4: i64) -> World {
        let mut w = World {
            attempt_id: 1,
            series_exists: true,
            next_no: 9,
            ..World::default()
        };
        w.trades.insert(T1, 3);
        w.trades.insert(T2, 5);
        w.net = Some(NetState {
            status,
            net_e4,
            petis: 4,
            w_e4: 40_000,
            fix: None,
            members: vec![T1, T2],
            credits: 0,
            link: None,
        });
        w
    }

    /// An EF net (+0.15 kg extra) with its OPEN `net_fix` ask `FIX_ASK`, not linked.
    pub fn ef() -> World {
        let mut w = World::with_net("AWAIT_FIX", 1_500);
        w.asks.push(ask(FIX_ASK, "net_fix", NET, "Q-005"));
        w
    }

    /// [`World::ef`] linked to chain `ROOT`, current invoice 900 `INV/25-26/0042`.
    pub fn ef_linked() -> World {
        let mut w = World::ef();
        w.link(ROOT);
        w
    }

    /// An SP net (-0.2 kg short) with its OPEN `carry_settle` ask `PICK_ASK`, not linked.
    pub fn sp() -> World {
        let mut w = World::with_net("AWAIT_PICK", -2_000);
        w.asks.push(ask(PICK_ASK, "carry_settle", NET, "Q-004"));
        w
    }

    /// A PD net (-0.2 kg short) with its OPEN `net_fix` ask `FIX_ASK`.
    pub fn pd() -> World {
        let mut w = World::with_net("PRICE_DIFF_AWAIT_FIX", -2_000);
        w.asks.push(ask(FIX_ASK, "net_fix", NET, "Q-006"));
        w
    }

    pub fn link(&mut self, root: i64) {
        if let Some(n) = self.net.as_mut() {
            n.link = Some(root);
        }
        self.invoice = Some((900, "INV/25-26/0042".into()));
    }

    pub fn net(&self) -> NetState {
        self.net.clone().unwrap()
    }

    pub fn ask(&self, id: i64) -> AskRow {
        self.asks.iter().find(|a| a.id == id).cloned().unwrap()
    }
}

pub fn ask(id: i64, kind: &'static str, net_id: i64, q_no: &str) -> AskRow {
    AskRow {
        id,
        kind,
        net_id,
        state: "OPEN",
        q_no: q_no.into(),
        answer: None,
    }
}

/// Shared fake state: the committed world, the call log and forced statement results.
#[derive(Default)]
pub struct Shared {
    pub world: World,
    pub log: Vec<Call>,
    pub force: HashMap<&'static str, VecDeque<Forced>>,
}

#[derive(Clone, Debug)]
pub enum Forced {
    Rows(u64),
    Value(Option<i64>),
}

/// What the bill double does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BillMode {
    Line,
    Note,
    Fail,
}

/// What the settle double returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettleMode {
    Settled,
    Refused,
    RateIncomplete,
}

#[derive(Clone, Default)]
pub struct Fake(pub Arc<Mutex<Shared>>);

impl Fake {
    pub fn new(world: World) -> Fake {
        Fake(Arc::new(Mutex::new(Shared {
            world,
            ..Shared::default()
        })))
    }

    pub fn world(&self) -> World {
        self.0.lock().unwrap().world.clone()
    }

    pub fn log(&self) -> Vec<Call> {
        self.0.lock().unwrap().log.clone()
    }

    pub fn clear_log(&self) {
        self.0.lock().unwrap().log.clear();
    }

    pub fn force(&self, sql: &'static str, f: Forced) {
        self.0
            .lock()
            .unwrap()
            .force
            .entry(sql)
            .or_default()
            .push_back(f);
    }

    fn take_forced(&self, sql: &'static str) -> Option<Forced> {
        self.0
            .lock()
            .unwrap()
            .force
            .get_mut(sql)
            .and_then(VecDeque::pop_front)
    }

    fn push(&self, c: Call) {
        self.0.lock().unwrap().log.push(c);
    }

    pub fn asks(&self) -> NetAsks {
        self.asks_with(BillMode::Line, SettleMode::Settled, true)
    }

    pub fn asks_with(&self, bill: BillMode, settle: SettleMode, rates: bool) -> NetAsks {
        NetAsks::new(
            Arc::new(self.clone()),
            Arc::new(self.clone()),
            Arc::new(self.clone()),
            Arc::new(FakeBill {
                fake: self.clone(),
                mode: bill,
            }),
            Arc::new(FakeSettle {
                fake: self.clone(),
                mode: settle,
            }),
            Arc::new(FakeRates {
                fake: self.clone(),
                present: rates,
            }),
        )
    }

    /// The SQL texts run, in order, without params.
    pub fn sqls(&self) -> Vec<&'static str> {
        self.log()
            .into_iter()
            .filter_map(|c| match c {
                Call::Sql(s, _) => Some(s),
                _ => None,
            })
            .collect()
    }

    pub fn count(&self, sql: &str) -> usize {
        self.sqls().iter().filter(|s| **s == sql).count()
    }

    pub fn commits(&self) -> usize {
        self.log().iter().filter(|c| **c == Call::Commit).count()
    }

    pub fn begins(&self) -> usize {
        self.log().iter().filter(|c| **c == Call::Begin).count()
    }

    pub fn claims(&self) -> usize {
        self.log()
            .iter()
            .filter(|c| matches!(c, Call::Claim(_)))
            .count()
    }

    pub fn bills(&self) -> usize {
        self.log()
            .iter()
            .filter(|c| matches!(c, Call::Bill { .. }))
            .count()
    }

    pub fn appends(&self) -> Vec<NewEvent> {
        self.log()
            .into_iter()
            .filter_map(|c| match c {
                Call::Append(e) => Some(e),
                _ => None,
            })
            .collect()
    }

    /// Statements run by this unit (not a fake's) that write: UPDATE or INSERT.
    pub fn writes(&self) -> Vec<&'static str> {
        self.sqls()
            .into_iter()
            .filter(|s| s.starts_with("UPDATE") || s.starts_with("INSERT"))
            .collect()
    }
}

/// Maps a recorded statement to its `lock_order.txt` slot; unlocked reads map to `None`.
pub fn slot(sql: &str) -> Option<(&'static str, StepMode)> {
    Some(match sql {
        s if s == MSG_CLAIM_FENCE_SQL => ("msg_claim", StepMode::ForUpdate),
        s if s == TRADE_LOCK_SQL => ("trade", StepMode::ForUpdate),
        s if s == FAKE_STAMP => ("trade", StepMode::Update),
        s if s == NET_LOCK_SQL => ("delivery_net", StepMode::ForUpdate),
        s if s == NET_EXTRA_BILLED_CAS_SQL || s == PICK_NET_CAS_SQL || s == FAKE_SETTLE_CAS => {
            ("delivery_net", StepMode::Update)
        }
        s if s == FAKE_DOC => ("doc", StepMode::ForUpdate),
        s if s == FAKE_INVOICE => ("invoice", StepMode::ForUpdate),
        s if s == ASK_SERIES_UPSERT_SQL => ("series", StepMode::Insert),
        s if s == ASK_SERIES_LOCK_SQL || s == FAKE_SERIES => ("series", StepMode::ForUpdate),
        s if s == ASK_SERIES_BUMP_SQL => ("series", StepMode::Update),
        s if s == FAKE_NOTE => ("note", StepMode::Insert),
        s if s == FAKE_NOTE_NUMBER => ("note_number", StepMode::Insert),
        s if s == FIX_ASK_ANSWER_CAS_SQL
            || s == FIX_ASK_STORE_SQL
            || s == PICK_ASK_ANSWER_CAS_SQL =>
        {
            ("ask", StepMode::Update)
        }
        s if s == NET_FIX_ASK_INSERT_SQL => ("ask", StepMode::Insert),
        s if s == SEAM_OUTBOX_SQL || s == NET_FIX_ASK_OUTBOX_SQL => ("outbox", StepMode::Insert),
        s if s == FAKE_APPEND => ("ledger_head", StepMode::Append),
        _ => return None,
    })
}

/// The recorded slot sequence with consecutive repeats folded (several outbox rows or appends).
pub fn slot_path(fake: &Fake) -> Vec<(&'static str, StepMode)> {
    let mut out: Vec<(&'static str, StepMode)> = Vec::new();
    for s in fake.sqls() {
        if let Some(step) = slot(s)
            && out.last() != Some(&step)
        {
            out.push(step);
        }
    }
    out
}

fn text(p: &Param) -> String {
    match p {
        Param::Text(t) => t.to_string(),
        Param::I64(i) => i.to_string(),
        Param::Bool(b) => b.to_string(),
    }
}

fn int(p: Option<&Param>) -> i64 {
    match p {
        Some(Param::I64(i)) => *i,
        Some(Param::Text(t)) => t.parse().unwrap_or(-1),
        _ => -1,
    }
}

/// The 0214 status codes of `NET_LOCK_SQL`.
fn status_code(s: &str) -> i64 {
    match s {
        "NET_ZERO" => 1,
        "AWAIT_FIX" => 2,
        "EXTRA_BILLED" => 3,
        "AWAIT_PICK" => 4,
        "CARRIED" => 5,
        "PRICE_DIFF_AWAIT_FIX" => 6,
        "SETTLED" => 7,
        "FULFILLED" => 8,
        _ => 0,
    }
}

fn to_status(s: &str) -> &'static str {
    match s {
        "CARRIED" => "CARRIED",
        "PRICE_DIFF_AWAIT_FIX" => "PRICE_DIFF_AWAIT_FIX",
        other => panic!("unexpected pick status {other}"),
    }
}

/// `trim_scale(e4 / 10000.0)::text`, as the outbox SQL prints the qty.
pub fn e4_text(v: i64) -> String {
    let (whole, frac) = (v / 10_000, v % 10_000);
    if frac == 0 {
        return whole.to_string();
    }
    format!("{whole}.{frac:04}")
        .trim_end_matches('0')
        .to_owned()
}

pub struct FakeTx {
    fake: Fake,
    staged: World,
}

impl FakeTx {
    fn run(&mut self, sql: &'static str, p: &[Param]) -> (u64, Option<i64>) {
        let w = &mut self.staged;
        let net_id = || int(p.first());
        match sql {
            s if s == LOCK_TIMEOUT_SQL => (1, None),
            s if s == MSG_CLAIM_FENCE_SQL => (1, Some(w.attempt_id)),
            s if s == MEMBER_NEXT_SQL => {
                let (n, after) = (int(p.first()), int(p.get(1)));
                let next = w
                    .net
                    .as_ref()
                    .filter(|_| n == NET)
                    .and_then(|net| net.members.iter().copied().find(|t| *t > after));
                (u64::from(next.is_some()), next)
            }
            s if s == TRADE_LOCK_SQL => {
                let list = p.first().map(text).unwrap_or_default();
                let ids: Vec<i64> = list
                    .trim_matches(['{', '}'])
                    .split(',')
                    .map(|t| t.parse().unwrap())
                    .collect();
                let n = ids.iter().filter(|t| w.trades.contains_key(t)).count();
                (n as u64, None)
            }
            s if s == TRADE_VERSION_SQL => (1, w.trades.get(&int(p.first())).copied()),
            s if s == NET_LOCK_SQL => {
                let v = w
                    .net
                    .as_ref()
                    .filter(|_| net_id() == NET)
                    .map(|n| status_code(n.status));
                (u64::from(v.is_some()), v)
            }
            s if s == NET_E4_SQL => (1, w.net.as_ref().map(|n| n.net_e4)),
            s if s == NET_PETIS_SQL => (1, w.net.as_ref().map(|n| n.petis)),
            s if s == NET_W_SQL => (1, w.net.as_ref().map(|n| n.w_e4)),
            s if s == NET_LINK_SQL => (1, w.net.as_ref().and_then(|n| n.link)),
            s if s == FIX_ASK_OPEN_READ_SQL => {
                let (id, n) = (int(p.first()), int(p.get(1)));
                let hit = w.asks.iter().any(|a| {
                    a.id == id
                        && a.kind == "net_fix"
                        && a.net_id == n
                        && a.state == "OPEN"
                        && a.answer.is_none()
                });
                (u64::from(hit), hit.then_some(id))
            }
            s if s == NET_EXTRA_BILLED_CAS_SQL => match w.net.as_mut() {
                Some(n) if net_id() == NET && n.status == "AWAIT_FIX" => {
                    n.status = "EXTRA_BILLED";
                    n.fix = Some((int(p.get(1)), int(p.get(2)), int(p.get(3))));
                    (1, None)
                }
                _ => (0, None),
            },
            s if s == FIX_ASK_ANSWER_CAS_SQL || s == FIX_ASK_STORE_SQL => {
                let (id, n) = (int(p.first()), int(p.get(3)));
                let answered = s == FIX_ASK_ANSWER_CAS_SQL;
                match w.asks.iter_mut().find(|a| {
                    a.id == id
                        && a.kind == "net_fix"
                        && a.net_id == n
                        && a.state == "OPEN"
                        && a.answer.is_none()
                }) {
                    Some(a) => {
                        a.answer = p.get(1).map(text);
                        if answered {
                            a.state = "ANSWERED";
                        }
                        (1, None)
                    }
                    None => (0, None),
                }
            }
            s if s == SEAM_OUTBOX_SQL || s == NET_FIX_ASK_OUTBOX_SQL => {
                let row = if s == NET_FIX_ASK_OUTBOX_SQL {
                    let net = w.net.as_ref().unwrap();
                    format!(
                        "wa_reply|{}|{} Net short {} kg, {} peti. Reply to this message with MCX and premium, e.g. \"1,52,000 500\".",
                        text(&p[0]),
                        text(&p[1]),
                        e4_text(int(p.get(3))),
                        net.petis
                    )
                } else {
                    p.iter().map(text).collect::<Vec<_>>().join("|")
                };
                w.outbox.push(row);
                (1, None)
            }
            s if s == PICK_NET_CAS_SQL => match w.net.as_mut() {
                Some(n) if net_id() == NET && n.status == "AWAIT_PICK" => {
                    n.status = to_status(&text(&p[1]));
                    (1, None)
                }
                _ => (0, None),
            },
            s if s == P_REM_SQL => (1, w.net.as_ref().map(|n| -n.net_e4 - n.credits)),
            s if s == ASK_SERIES_UPSERT_SQL => {
                if w.series_exists {
                    (0, None)
                } else {
                    w.series_exists = true;
                    w.next_no = 1;
                    (1, None)
                }
            }
            s if s == ASK_SERIES_LOCK_SQL => (1, w.series_exists.then_some(w.next_no)),
            s if s == ASK_SERIES_BUMP_SQL => {
                w.next_no += 1;
                (1, None)
            }
            s if s == PICK_ASK_ANSWER_CAS_SQL => {
                let (id, n) = (int(p.first()), int(p.get(3)));
                match w.asks.iter_mut().find(|a| {
                    a.id == id && a.kind == "carry_settle" && a.net_id == n && a.state == "OPEN"
                }) {
                    Some(a) => {
                        a.state = "ANSWERED";
                        a.answer = p.get(1).map(text);
                        (1, None)
                    }
                    None => (0, None),
                }
            }
            s if s == NET_FIX_ASK_INSERT_SQL => {
                let n = int(p.get(2));
                if w.asks.iter().any(|a| a.net_id == n && a.state == "OPEN") {
                    return (0, None);
                }
                let id = w.asks.iter().map(|a| a.id).max().unwrap_or(0) + 1;
                w.asks.push(AskRow {
                    id,
                    kind: "net_fix",
                    net_id: n,
                    state: "OPEN",
                    q_no: text(&p[0]),
                    answer: None,
                });
                (1, None)
            }
            s if s == CURRENT_INVOICE_SQL => {
                let id = w
                    .net
                    .as_ref()
                    .and_then(|n| n.link)
                    .and(w.invoice.as_ref().map(|i| i.0));
                (u64::from(id.is_some()), id)
            }
            s if s == INVOICE_NO_LEN_SQL => (
                1,
                w.invoice
                    .as_ref()
                    .filter(|i| i.0 == int(p.first()))
                    .map(|i| i.1.len() as i64),
            ),
            s if s == INVOICE_NO_CHUNK_SQL => {
                let from = usize::try_from(int(p.get(1))).unwrap() - 1;
                let bytes = w.invoice.as_ref().unwrap().1.as_bytes();
                let mut chunk = [0_u8; 8];
                for (i, b) in bytes.iter().skip(from).take(8).enumerate() {
                    chunk[i] = *b;
                }
                (1, Some(i64::from_be_bytes(chunk)))
            }
            s if s == FAKE_FINISH => {
                w.done.insert(text(&p[0]), text(&p[1]));
                (1, None)
            }
            s if s == FAKE_APPEND => {
                w.events.push((text(&p[0]), text(&p[1])));
                (1, None)
            }
            s if s == FAKE_LINE => {
                w.lines += 1;
                (1, None)
            }
            s if s == FAKE_NOTE => {
                w.notes += 1;
                (1, None)
            }
            s if s == FAKE_SETTLE_CAS => match w.net.as_mut() {
                Some(n) if n.status == "PRICE_DIFF_AWAIT_FIX" => {
                    n.status = "SETTLED";
                    n.fix = Some((int(p.first()), int(p.get(1)), int(p.get(2))));
                    (1, None)
                }
                _ => (0, None),
            },
            s if s == FAKE_STAMP => {
                w.stamps += 1;
                (2, None)
            }
            s if s == FAKE_DOC
                || s == FAKE_INVOICE
                || s == FAKE_SERIES
                || s == FAKE_NOTE_NUMBER =>
            {
                (1, None)
            }
            other => panic!("unexpected SQL: {other}"),
        }
    }

    fn step(&mut self, sql: &'static str, p: &[Param]) -> (u64, Option<i64>) {
        self.fake.push(Call::Sql(sql, p.to_vec()));
        let out = self.run(sql, p);
        match self.fake.take_forced(sql) {
            Some(Forced::Rows(n)) => (n, out.1),
            Some(Forced::Value(v)) => (out.0, v),
            None => out,
        }
    }
}

#[async_trait]
impl Tx for FakeTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        let mut s = self.fake.0.lock().unwrap();
        s.log.push(Call::Commit);
        s.world = self.staged;
        Ok(())
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        Ok(self.step(sql, params).0)
    }

    async fn fetch_i64(
        &mut self,
        sql: &'static str,
        params: &[Param],
    ) -> Result<Option<i64>, Error> {
        Ok(self.step(sql, params).1)
    }
}

#[async_trait]
impl Db for Fake {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        self.push(Call::Begin);
        Ok(Box::new(FakeTx {
            fake: self.clone(),
            staged: self.world(),
        }))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

#[async_trait]
impl Idem for Fake {
    async fn claim(&self, key: &str, _t0: Mono) -> Result<Claim, Error> {
        self.push(Call::Claim(key.to_owned()));
        let w = self.world();
        Ok(match w.done.get(key) {
            Some(r) => Claim::Done(stored_200(r)),
            None => Claim::InProgress {
                lease: Mono::from_duration(std::time::Duration::from_secs(60)),
                attempt_id: i32::try_from(w.attempt_id).unwrap(),
            },
        })
    }

    async fn finish(
        &self,
        tx: &mut Box<dyn Tx>,
        key: &str,
        attempt_id: i32,
        result: StoredResult,
    ) -> Result<(), Error> {
        assert_eq!(result.http_status, Some(200));
        assert_eq!(i64::from(attempt_id), self.world().attempt_id);
        tx.execute(
            FAKE_FINISH,
            &[
                Param::Text(key.to_owned().into()),
                Param::Text(result.result.unwrap_or_default().into()),
            ],
        )
        .await
        .map(|_| ())
    }

    async fn cas_takeover(&self, _key: &str) -> Result<Option<i32>, Error> {
        unreachable!("not used by net_ask")
    }

    async fn sweep(&self) -> Result<u32, Error> {
        unreachable!("not used by net_ask")
    }

    fn dup_key(
        &self,
        _party_id: PartyId,
        _commodity_id: CommodityId,
        _qty: Qty,
        _premium_paise: Option<Money>,
        _trade_day: toolaah_ports::IstDate,
    ) -> [u8; 32] {
        unreachable!("not used by net_ask")
    }

    async fn release_own(&self, _pairs: &[(String, i32)]) -> Result<(), Error> {
        unreachable!("not used by net_ask")
    }
}

#[async_trait]
impl Ledger for Fake {
    async fn append(&self, tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
        self.push(Call::Append(event.clone()));
        tx.execute(
            FAKE_APPEND,
            &[
                Param::Text(event.action.clone().into()),
                Param::Text(event.after.clone().unwrap_or_default().into()),
            ],
        )
        .await?;
        Ok(EventSeq::new(1))
    }

    async fn reverse(
        &self,
        _tx: &mut Box<dyn Tx>,
        _reverses: EventSeq,
        _event: NewEvent,
    ) -> Result<EventSeq, Error> {
        unreachable!("net_ask never reverses")
    }

    async fn verify_chain(&self) -> Result<EventSeq, Error> {
        unreachable!("not used by net_ask")
    }
}

fn note_event(kind: &str) -> NewEvent {
    let mut ev = NewEvent::new(
        AT,
        "seam",
        Source::Wa,
        kind.to_owned(),
        "note",
        "9",
        toolaah_types::Version::INITIAL,
    );
    ev.after = Some(r#"{"note_number":"DN-1"}"#.into());
    ev
}

pub struct FakeBill {
    fake: Fake,
    mode: BillMode,
}

#[async_trait]
impl NetBill for FakeBill {
    async fn bill(
        &self,
        tx: &mut Box<dyn Tx>,
        _ctx: &WriteCtx,
        _at: UtcTime,
        net: &NetRow,
        fix: Fix,
    ) -> Result<NetBillOutcome, Error> {
        self.fake.push(Call::Bill {
            net_id: net.id,
            fix,
        });
        if self.mode == BillMode::Fail {
            return Err(Error::new(
                ErrorCode::Busy,
                "bill: invoice superseded twice",
            ));
        }
        tx.execute(FAKE_DOC, &[]).await?;
        tx.execute(FAKE_INVOICE, &[]).await?;
        Ok(match self.mode {
            BillMode::Note => {
                tx.execute(FAKE_SERIES, &[]).await?;
                tx.execute(FAKE_NOTE, &[]).await?;
                tx.execute(FAKE_NOTE_NUMBER, &[]).await?;
                NetBillOutcome::NetExtraNote {
                    inv_no: "INV/25-26/0042".into(),
                    events: vec![note_event("note.issue")],
                    outbox: vec![("render".into(), r#"{"note_id":9}"#.into())],
                }
            }
            _ => {
                tx.execute(FAKE_LINE, &[]).await?;
                NetBillOutcome::Line {
                    inv_no: "INV/25-26/0042".into(),
                }
            }
        })
    }
}

pub struct FakeSettle {
    fake: Fake,
    mode: SettleMode,
}

#[async_trait]
impl NetSettle for FakeSettle {
    async fn settle(
        &self,
        tx: &mut Box<dyn Tx>,
        _ctx: &WriteCtx,
        _at: UtcTime,
        _net: &NetRow,
        members: &[NetMember],
        fix: Fix,
    ) -> Result<NetSettleOutcome, Error> {
        self.fake.push(Call::Settle {
            members: members.to_vec(),
            fix,
        });
        if self.mode == SettleMode::Refused {
            return Ok(NetSettleOutcome::Refused);
        }
        let fix_params = [
            Param::I64(fix.0.paise()),
            Param::I64(fix.1.paise()),
            Param::I64(fix.2.paise()),
        ];
        tx.execute(FAKE_SETTLE_CAS, &fix_params).await?;
        if self.mode == SettleMode::RateIncomplete {
            return Ok(NetSettleOutcome::RateIncomplete);
        }
        tx.execute(FAKE_STAMP, &[]).await?;
        tx.execute(FAKE_SERIES, &[]).await?;
        tx.execute(FAKE_NOTE, &[]).await?;
        tx.execute(FAKE_NOTE_NUMBER, &[]).await?;
        Ok(NetSettleOutcome::Settled {
            events: vec![note_event("settle.a"), note_event("settle.b")],
            outbox: vec![("render".into(), r#"{"note_id":10}"#.into())],
        })
    }
}

pub struct FakeRates {
    fake: Fake,
    present: bool,
}

#[async_trait]
impl NetMemberRates for FakeRates {
    async fn all_present(
        &self,
        _tx: &mut Box<dyn Tx>,
        members: &[NetMember],
    ) -> Result<bool, Error> {
        self.fake.push(Call::Rates(members.len()));
        Ok(self.present)
    }
}

pub fn wa_ctx(key: &str) -> WriteCtx {
    let mut c = WriteCtx::new(Source::Wa, "919800000002");
    c.msg_id = Some(format!("wamid.{key}"));
    c
}

pub fn fix_req(key: &str) -> NetFixReq {
    fix_req_for(key, FIX_ASK, NET)
}

pub fn fix_req_for(key: &str, ask_id: i64, net_id: i64) -> NetFixReq {
    NetFixReq {
        key: key.to_owned(),
        t0: Mono::from_duration(std::time::Duration::ZERO),
        ctx: wa_ctx(key),
        at: AT,
        ask_id: AskId::new(ask_id),
        net_id,
        fix: FIX,
    }
}

pub fn pick_req(key: &str, kind: NetPickKind, channel: PickChannel) -> NetPickReq {
    let ctx = match channel {
        PickChannel::Wa => wa_ctx(key),
        PickChannel::Ui => WriteCtx::new(Source::Ui, "ui"),
    };
    NetPickReq {
        key: key.to_owned(),
        t0: Mono::from_duration(std::time::Duration::ZERO),
        ctx,
        at: AT,
        channel,
        ask_id: AskId::new(PICK_ASK),
        net_id: NET,
        kind,
        issuer_id: IssuerId::new(1),
        chat_jid: JID.to_owned(),
    }
}

/// `StoredResult` is `#[non_exhaustive]`: the 200 result with `body`.
pub fn stored_200(body: &str) -> StoredResult {
    let mut r = StoredResult::default();
    r.http_status = Some(200);
    r.result = Some(body.to_owned());
    r
}

/// Asserts `r` is the 2030 refusal.
pub fn assert_refused<T: std::fmt::Debug>(r: Result<T, NetAskError>) {
    match r {
        Err(e @ NetAskError::Refused) => {
            assert_eq!(e.code(), 2030);
            assert_eq!(e.name(), "SHORT_PICK_REFUSED");
            assert_eq!(NetAskError::HTTP_STATUS, 409);
        }
        other => panic!("expected 2030 SHORT_PICK_REFUSED, got {other:?}"),
    }
}

/// Asserts `r` is the 2031 refusal.
pub fn assert_rate_incomplete<T: std::fmt::Debug>(r: Result<T, NetAskError>) {
    match r {
        Err(e @ NetAskError::RateIncomplete) => {
            assert_eq!(e.code(), 2031);
            assert_eq!(e.name(), "NET_BOOKED_RATE_INCOMPLETE");
            assert_eq!(NetAskError::HTTP_STATUS, 409);
        }
        other => panic!("expected 2031 NET_BOOKED_RATE_INCOMPLETE, got {other:?}"),
    }
}

/// Asserts the refusal left the committed world as it was, with no commit and no append.
pub fn assert_zero_writes(fake: &Fake, before: &World) {
    assert_eq!(&fake.world(), before, "a refusal commits nothing");
    assert_eq!(fake.commits(), 0, "no commit on a refusal");
    assert!(fake.appends().is_empty(), "no append on a refusal");
}

/// The index of the first call matching `pred`.
pub fn pos(log: &[Call], pred: impl Fn(&Call) -> bool) -> usize {
    log.iter()
        .position(pred)
        .unwrap_or_else(|| panic!("call not found in {log:#?}"))
}

pub fn is_sql(c: &Call, sql: &str) -> bool {
    matches!(c, Call::Sql(s, _) if *s == sql)
}

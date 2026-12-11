//! The replay runner (04-lld/02-w2-ops.md §6): for each golden case, post
//! its messages to the stub webhook, drive the fake clock until the core
//! claim settles, then collect the stub-recorded sends and the DB counts
//! and compare them with `expect`.

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroU32;
use std::thread;
use std::time::Duration;

use serde_json::Value;

use super::addrs;
use super::clock::{ClockControl, ClockError};
use super::corpus::{self, CorpusError, Expect, GoldenCase};
use super::db::{Db, DbError};
use super::lock::StackLock;
use super::stub::{SendRecord, Stub, StubError, digits};
use super::timing::{Stopwatch, TimingRecord};
use crate::stack::{RetryPolicy, StackError, wait_healthy};

/// The 👀 "seen" reaction (FR-76 claim ack).
pub const EYES: &str = "👀";
/// The 👍 "done" reaction.
pub const THUMBS_UP: &str = "👍";

/// Polling and budget knobs.
#[derive(Debug, Clone, Copy)]
pub struct Config {
    /// Real pause between polls.
    pub poll_pause: Duration,
    /// Fake time advanced per poll while the claim is open (ms).
    pub step_ms: u64,
    /// Fake time after which an open claim stops being driven (ms): past
    /// the NFR-1 max reply and the lease (03-hld-wa-path §1).
    pub max_fake_ms: u64,
    /// Fake time after which a message with no claim row is treated as
    /// settled (ms).
    pub no_claim_settle_ms: u64,
    /// Polls after the claim settles, waiting for outbox sends.
    pub grace_polls: u32,
    /// Real-time cap per message.
    pub max_real: Duration,
    /// Per-request timeout.
    pub http_timeout: Duration,
    /// How long to wait for another test process to release the stack.
    pub lock_wait: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            poll_pause: Duration::from_millis(20),
            step_ms: 250,
            max_fake_ms: 63_000,
            no_claim_settle_ms: 10_000,
            grace_polls: 50,
            max_real: Duration::from_secs(30),
            http_timeout: Duration::from_secs(5),
            lock_wait: Duration::from_secs(20 * 60),
        }
    }
}

/// Every way a replay fails before it can be judged.
#[derive(Debug)]
pub enum RunError {
    Lock(std::io::Error),
    /// A service has no published address in `stack::SERVICES`.
    NoAddr(&'static str),
    Stack {
        service: &'static str,
        err: StackError,
    },
    Stub(StubError),
    Clock(ClockError),
    Db(DbError),
    Corpus(CorpusError),
    /// A case cannot be replayed as written.
    Case {
        id: String,
        why: String,
    },
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Lock(e) => write!(f, "stack lock: {e}"),
            Self::NoAddr(s) => write!(f, "{s} has no published host address"),
            Self::Stack { service, err } => write!(
                f,
                "{service} not healthy ({err}); start the stack: docker compose -f compose.test.yml up -d --wait"
            ),
            Self::Stub(e) => write!(f, "{e}"),
            Self::Clock(e) => write!(f, "fake clock: {e}"),
            Self::Db(e) => write!(f, "{e}"),
            Self::Corpus(e) => write!(f, "{e}"),
            Self::Case { id, why } => write!(f, "case {id}: {why}"),
        }
    }
}

impl std::error::Error for RunError {}

impl From<StubError> for RunError {
    fn from(e: StubError) -> Self {
        Self::Stub(e)
    }
}
impl From<ClockError> for RunError {
    fn from(e: ClockError) -> Self {
        Self::Clock(e)
    }
}
impl From<DbError> for RunError {
    fn from(e: DbError) -> Self {
        Self::Db(e)
    }
}
impl From<CorpusError> for RunError {
    fn from(e: CorpusError) -> Self {
        Self::Corpus(e)
    }
}

/// A case with message ids rewritten to be unique for this run.
#[derive(Debug, Clone)]
pub struct Prepared {
    pub case_id: String,
    pub messages: Vec<Value>,
    pub msg_ids: Vec<String>,
    pub chat_jid: String,
    pub chat_digits: String,
}

/// What one case produced.
#[derive(Debug, Clone, Default)]
pub struct CaseOutcome {
    pub case_id: String,
    pub msg_ids: Vec<String>,
    pub bridge_statuses: Vec<u16>,
    pub timings: Vec<TimingRecord>,
    /// Final `msg_claim` states per message id.
    pub claim_states: BTreeMap<String, Vec<String>>,
    pub writes: u64,
    pub trades: u64,
    pub events: u64,
    pub asks: u64,
    pub sends: Vec<SendRecord>,
}

impl CaseOutcome {
    /// Text bodies of the case's text sends.
    pub fn replies(&self) -> Vec<&str> {
        self.sends
            .iter()
            .filter(|s| s.kind == "text")
            .filter_map(SendRecord::message)
            .collect()
    }

    pub fn has_reaction(&self, emoji: &str) -> bool {
        self.sends
            .iter()
            .any(|s| s.kind == "reaction" && s.emoji() == Some(emoji))
    }
}

/// Mismatches between an outcome and `expect`; empty means pass.
pub fn check(expect: &Expect, out: &CaseOutcome) -> Vec<String> {
    let mut bad = Vec::new();
    for (i, st) in out.bridge_statuses.iter().enumerate() {
        if !(200..300).contains(st) {
            bad.push(format!(
                "message {i}: bridge answered the webhook with {st}"
            ));
        }
    }
    if out.writes != expect.writes {
        bad.push(format!(
            "writes: expected {}, got {}",
            expect.writes, out.writes
        ));
    }
    if expect.writes == 0 && out.trades != 0 {
        bad.push(format!(
            "expected 0 writes but {} trade row(s) exist",
            out.trades
        ));
    }
    if out.asks != expect.asks {
        bad.push(format!("asks: expected {}, got {}", expect.asks, out.asks));
    }
    let eyes = out.has_reaction(EYES);
    if eyes != expect.eyes {
        bad.push(format!("eyes: expected {}, got {eyes}", expect.eyes));
    }
    let replies = out.replies();
    match &expect.reply_re {
        Some(re) => {
            if !replies.iter().any(|r| re.is_match(r)) {
                bad.push(format!(
                    "no reply matched /{}/ ({} text send(s))",
                    re.as_str(),
                    replies.len()
                ));
            }
        }
        None if expect.asks == 0 && !replies.is_empty() => {
            bad.push(format!(
                "expected no reply, got {} text send(s)",
                replies.len()
            ));
        }
        None => {}
    }
    bad
}

/// Healthy stack + DB + exclusive use of the stub log.
pub struct Runner {
    pub stub: Stub,
    pub clock: ClockControl,
    pub db: Db,
    pub sw: Stopwatch,
    pub cfg: Config,
    nonce: String,
    counter: u64,
    _lock: StackLock,
}

impl fmt::Debug for Runner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Runner")
            .field("nonce", &self.nonce)
            .finish()
    }
}

fn addr_of(service: &'static str) -> Result<std::net::SocketAddr, RunError> {
    addrs::host_addr(service).ok_or(RunError::NoAddr(service))
}

impl Runner {
    /// Takes the stack lock, waits for every service, connects to the DB
    /// and empties the stub log. Any failure is an `Err`, never a skip.
    pub fn connect(cfg: Config) -> Result<Self, RunError> {
        let lock = StackLock::acquire(cfg.lock_wait, Duration::from_millis(100))
            .map_err(RunError::Lock)?;
        let policy = RetryPolicy {
            attempts: NonZeroU32::MIN.saturating_add(2),
            timeout: Duration::from_secs(2),
            pause: Duration::from_millis(500),
        };
        for service in [addrs::CORE, addrs::AI_ADAPTER, addrs::BRIDGE, addrs::STUB] {
            let addr = addr_of(service)?;
            let path = addrs::health_path(service).ok_or(RunError::NoAddr(service))?;
            wait_healthy(addr, path, &policy).map_err(|err| RunError::Stack { service, err })?;
        }
        let stub = Stub::new(addr_of(addrs::STUB)?, cfg.http_timeout);
        stub.healthz()?;
        let clock = ClockControl::new(
            addr_of(addrs::CORE)?,
            addr_of(addrs::BRIDGE)?,
            cfg.http_timeout,
        );
        let db = Db::connect(
            addr_of(addrs::POSTGRES)?,
            addrs::DB_USER,
            addrs::DB_NAME,
            &addrs::db_password_file(),
            cfg.http_timeout,
        )?;
        stub.reset()?;
        let sw = Stopwatch::new();
        let nonce = format!("{:X}{:X}", sw.wall_micros(), std::process::id());
        Ok(Self {
            stub,
            clock,
            db,
            sw,
            cfg,
            nonce,
            counter: 0,
            _lock: lock,
        })
    }

    /// Loads the golden booking corpus (fails closed).
    pub fn load_corpus() -> Result<Vec<GoldenCase>, RunError> {
        Ok(corpus::load_dir(&addrs::golden_booking_dir())?)
    }

    /// A fresh message id unique to this run.
    pub fn fresh_id(&mut self) -> String {
        self.counter += 1;
        format!("RPL{}N{}", self.nonce, self.counter)
    }

    /// Rewrites every message id in `case` (and every exact reference to
    /// one, such as a quoted reply id) to a fresh id.
    pub fn prepare(&mut self, case: &GoldenCase) -> Result<Prepared, RunError> {
        let mut map = BTreeMap::new();
        for m in &case.messages {
            let old = corpus::msg_id(m).ok_or_else(|| RunError::Case {
                id: case.id.clone(),
                why: "message has no payload.id".into(),
            })?;
            if !map.contains_key(old) {
                let new = self.fresh_id();
                map.insert(old.to_string(), new);
            }
        }
        let messages: Vec<Value> = case.messages.iter().map(|m| rewrite(m, &map)).collect();
        let msg_ids: Vec<String> = messages
            .iter()
            .filter_map(|m| corpus::msg_id(m).map(str::to_string))
            .collect();
        let chat_jid = messages
            .first()
            .and_then(corpus::chat_jid)
            .ok_or_else(|| RunError::Case {
                id: case.id.clone(),
                why: "first message has no payload.chat_id / payload.from".into(),
            })?
            .to_string();
        let chat_digits = digits(&chat_jid);
        Ok(Prepared {
            case_id: case.id.clone(),
            messages,
            msg_ids,
            chat_jid,
            chat_digits,
        })
    }

    /// Replays a whole case and collects its outcome.
    pub fn replay_case(&mut self, case: &GoldenCase) -> Result<CaseOutcome, RunError> {
        let prepared = self.prepare(case)?;
        self.replay_prepared(&prepared, Some(&case.expect))
    }

    /// Replays prepared messages in order. `expect` only shortens the wait
    /// once every positive expectation is met; it never changes counts.
    pub fn replay_prepared(
        &mut self,
        p: &Prepared,
        expect: Option<&Expect>,
    ) -> Result<CaseOutcome, RunError> {
        let ask_mark = self.db.ask_mark()?;
        let seq_before = self.stub.last_seq()?;
        let mut out = CaseOutcome {
            case_id: p.case_id.clone(),
            msg_ids: p.msg_ids.clone(),
            ..CaseOutcome::default()
        };
        let last = p.messages.len().saturating_sub(1);
        for (i, msg) in p.messages.iter().enumerate() {
            let id = corpus::msg_id(msg).unwrap_or_default().to_string();
            let (timing, status, states) =
                self.replay_message(p, msg, &id, if i == last { expect } else { None })?;
            out.timings.push(timing);
            out.bridge_statuses.push(status);
            out.claim_states.insert(id, states);
        }
        out.sends = self
            .stub
            .sends_after(seq_before)?
            .into_iter()
            .filter(|s| relevant(s, p))
            .collect();
        out.writes = self.db.writes_for(&p.msg_ids)?;
        out.trades = self.db.trades_for(&p.msg_ids)?;
        out.events = self.db.events_for(&p.msg_ids)?;
        out.asks = self.db.asks_since(ask_mark, &p.chat_jid, &p.chat_digits)?;
        Ok(out)
    }

    fn replay_message(
        &mut self,
        p: &Prepared,
        msg: &Value,
        id: &str,
        expect: Option<&Expect>,
    ) -> Result<(TimingRecord, u16, Vec<String>), RunError> {
        let sw = self.sw;
        let start = sw.now();
        let mut excluded = Duration::ZERO;
        let mut timing = TimingRecord {
            case_id: p.case_id.clone(),
            msg_id: id.to_string(),
            ..TimingRecord::default()
        };

        let seq_before = sw.exclude(&mut excluded, || self.stub.last_seq())?;
        let hook = sw.exclude(&mut excluded, || self.stub.webhook(msg))?;
        timing.t[0] = Some(hook.t0_micros);

        let mut advanced: u64 = 0;
        let mut grace: u32 = 0;
        let mut states;
        loop {
            let sends: Vec<SendRecord> = sw
                .exclude(&mut excluded, || self.stub.sends_after(seq_before))?
                .into_iter()
                .filter(|s| relevant(s, p))
                .collect();
            if timing.t[7].is_none()
                && let Some(first) = sends
                    .iter()
                    .find(|s| !(s.kind == "reaction" && s.emoji() == Some(EYES)))
            {
                timing.t[7] = Some(first.received_at_micros);
                timing.fake_advance_ms = advanced;
            }
            states = sw.exclude(&mut excluded, || self.db.claim_states(id))?;
            let settled = (!states.is_empty() && states.iter().all(|s| s != "IN_PROGRESS"))
                || (states.is_empty() && advanced >= self.cfg.no_claim_settle_ms)
                || advanced >= self.cfg.max_fake_ms;
            if settled {
                if satisfied(expect, &sends, timing.t[7].is_some()) || grace >= self.cfg.grace_polls
                {
                    break;
                }
                grace += 1;
            } else {
                sw.exclude(&mut excluded, || self.clock.advance_ms(self.cfg.step_ms))?;
                advanced += self.cfg.step_ms;
            }
            if sw.now().saturating_sub(start) > self.cfg.max_real {
                break;
            }
            sw.exclude(&mut excluded, || thread::sleep(self.cfg.poll_pause));
        }
        timing.overhead = sw.now().saturating_sub(start).saturating_sub(excluded);
        Ok((timing, hook.bridge_status, states))
    }

    /// Replays every case in order; stops at the first harness error.
    pub fn replay_all(&mut self, cases: &[GoldenCase]) -> Result<Vec<CaseOutcome>, RunError> {
        cases.iter().map(|c| self.replay_case(c)).collect()
    }
}

/// True once every positive expectation is visible in the sends. With no
/// `expect` (a non-final message), true once any result send arrived.
fn satisfied(expect: Option<&Expect>, sends: &[SendRecord], has_result: bool) -> bool {
    let Some(e) = expect else {
        return has_result;
    };
    let positive = e.reply_re.is_some() || e.eyes || e.asks > 0 || e.writes > 0;
    if !positive {
        // Nothing to wait for: only the full grace proves nothing arrives.
        return false;
    }
    let eyes_ok = !e.eyes
        || sends
            .iter()
            .any(|s| s.kind == "reaction" && s.emoji() == Some(EYES));
    let reply_ok = match &e.reply_re {
        Some(re) => sends
            .iter()
            .filter(|s| s.kind == "text")
            .filter_map(SendRecord::message)
            .any(|m| re.is_match(m)),
        None => has_result,
    };
    eyes_ok && reply_ok
}

/// A send belongs to the case if it targets one of its messages or goes to
/// its chat.
pub fn relevant(s: &SendRecord, p: &Prepared) -> bool {
    if let Some(t) = s.target_msg_id()
        && p.msg_ids.iter().any(|id| id == t)
    {
        return true;
    }
    !p.chat_digits.is_empty() && s.phone_digits() == p.chat_digits
}

/// Replaces every string exactly equal to an old id with its new id.
pub fn rewrite(v: &Value, map: &BTreeMap<String, String>) -> Value {
    match v {
        Value::String(s) => Value::String(map.get(s).cloned().unwrap_or_else(|| s.clone())),
        Value::Array(a) => Value::Array(a.iter().map(|x| rewrite(x, map)).collect()),
        Value::Object(o) => Value::Object(
            o.iter()
                .map(|(k, x)| (k.clone(), rewrite(x, map)))
                .collect(),
        ),
        other => other.clone(),
    }
}

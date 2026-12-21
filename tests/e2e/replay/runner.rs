//! The replay runner (04-lld/02-w2-ops.md §6): for each golden case, post
//! its messages to the stub webhook, drive the fake clock until the core
//! claim settles, then collect the stub-recorded sends and the DB counts
//! and compare them with `expect`.
//!
//! CR-170 (D-650): the runner honours each case's `given`
//! ([`super::corpus::Given`]).
//!
//! - [`Runner::connect`] seeds the stack once per process
//!   ([`super::seed::seed`]: `notes/seed.sql`, the `seed.toml` parties,
//!   `fr60_bullion_jid` = the corpus group, `default_issuer`, and a restart
//!   of core, bridge and AI adapter only when a setting row was added), and
//!   connects to the DB at [`addrs::db_addr`] (`TOOLAAH_REPLAY_DB_ADDR`,
//!   default `127.0.0.1:55432`).
//! - [`Runner::prepare`] applies the case preconditions before its first
//!   message, so `replay_case`, `replay_all` and a hand-driven
//!   `prepare` + `replay_prepared` all get them: `isolated` (as the
//!   container superuser through `psql`: void earlier live WA trades of the
//!   seed parties or with replay ids, expire open asks of the group and the
//!   case's senders, fail stuck replay claims, kill pending sends to the
//!   group or a seed party number; no `event` row and no grant is touched),
//!   `no_prior_trade_for`, `party_tds` and `seed_bars` (a UI buy trade for a
//!   seed supplier dated a day before the first message, then the bars
//!   through `POST /v1/receipts`).
//! - With `clock_from_msg_ts`, each message sets the core and bridge clocks
//!   to its `payload.timestamp` right before it is posted (outside the
//!   overhead stopwatch).
//! - With `alloc_run_after`, `POST /v1/allotments/run` runs after the last
//!   message settles, for the counterparty of the trades the case wrote.
//!
//! CR-187 (D-667): each unsettled poll advances core and bridge by
//! [`timing::fake_step_ms`]. While the message's claim is `IN_PROGRESS` and
//! its reply (t7) has not been seen, that is the real time since the
//! previous advance (read through [`Stopwatch`], sub-ms remainder carried),
//! so the fake clock follows real time while core may be waiting on the
//! real-time provider. With no claim row yet, or once t7 is seen, it is the
//! fixed `step_ms`. `fake_advance_ms` is the exact fake time moved between
//! t0 and the poll that first saw t7, and the reply latency is
//! max(wall, fake) ([`TimingRecord::reply_latency_ms`]), so a provider wait
//! is counted once.
//!
//! CR-192 (D-672): a message is credited only with its own sends. Each poll
//! of [`Runner::replay_message`] keeps the [`relevant`] sends that are also
//! [`attributable`] to it: a send that targets an earlier message id of the
//! case is dropped; a send that targets this message is kept; any other
//! send (chat digits only) is kept only if it arrived at or after this
//! message's t0. t7 is [`first_reply`] of that subset, and [`satisfied`]
//! sees only that subset. The rule exists because `relevant()` also matches
//! by the chat digits every corpus case shares, and a non-final message
//! stops at its first result send, so a late send of the previous message
//! could land between the `last_seq` read and the next webhook post and be
//! taken as the next message's t7 (t7 < t0) or end its 👀 / result wait.
//! Late sends are dropped, not waited for. `out.sends`, the DB counts and
//! `check()` stay case-wide, filtered by `relevant` only.
//! A settled message ends its wait on [`satisfied`] and [`ask_sent`]: a
//! final message with `asks > 0` and no `reply_re` also needs an
//! attributable text send, so GC-03a's wait does not end at the 👍 before
//! its ask is sent.

use std::collections::BTreeMap;
use std::fmt;
use std::num::NonZeroU32;
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

use serde_json::Value;

use super::addrs;
use super::clock::{ClockControl, ClockError};
use super::corpus::{self, CorpusError, Expect, Given, GoldenCase};
use super::db::{Db, DbError};
use super::lock::StackLock;
use super::seed::{self, SeedParty};
use super::stub::{SendRecord, Stub, StubError, digits};
use super::timing::{self, PollPhase, Stopwatch, TimingRecord};
use crate::booking_post::db::psql_cmd;
use crate::booking_post::ops;
use crate::notes::api::{Booking, Core};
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
    /// The DB address override is bad (`TOOLAAH_REPLAY_DB_ADDR`).
    Addr(addrs::AddrError),
    /// The once-per-process stack seed failed.
    Seed(String),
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
            Self::Addr(e) => write!(f, "{e}"),
            Self::Seed(e) => write!(f, "{e}"),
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
    /// The case's preconditions (`given`).
    pub given: Given,
    /// Distinct senders (`payload.from`) of the case's messages.
    pub senders: Vec<String>,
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
        let db_addr = addrs::db_addr().map_err(RunError::Addr)?;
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
        seed::seed().map_err(RunError::Seed)?;
        let stub = Stub::new(addr_of(addrs::STUB)?, cfg.http_timeout);
        stub.healthz()?;
        let clock = ClockControl::new(
            addr_of(addrs::CORE)?,
            addr_of(addrs::BRIDGE)?,
            cfg.http_timeout,
        );
        let db = Db::connect(
            db_addr,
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
        let mut senders: Vec<String> = Vec::new();
        for m in &messages {
            if let Some(s) = corpus::sender_jid(m)
                && !senders.iter().any(|x| x == s)
            {
                senders.push(s.to_string());
            }
        }
        let p = Prepared {
            case_id: case.id.clone(),
            messages,
            msg_ids,
            chat_jid,
            chat_digits,
            given: case.given.clone(),
            senders,
        };
        self.apply_given(&p)?;
        Ok(p)
    }

    /// Applies the case's preconditions (module doc) before its first
    /// message. Every failure is a [`RunError::Case`].
    fn apply_given(&mut self, p: &Prepared) -> Result<(), RunError> {
        let g = &p.given;
        let case_err = |why: String| RunError::Case {
            id: p.case_id.clone(),
            why,
        };
        let needs_parties = g.isolated
            || g.no_prior_trade_for.is_some()
            || !g.party_tds.is_empty()
            || !g.seed_bars.is_empty();
        if !needs_parties {
            return Ok(());
        }
        let parties = seed::load_seed_parties().map_err(case_err)?;
        if g.isolated {
            let mut chats = vec![seed::CORPUS_GROUP_JID.to_string()];
            if p.chat_jid != seed::CORPUS_GROUP_JID {
                chats.push(p.chat_jid.clone());
            }
            chats.extend(p.senders.iter().cloned());
            let sql = seed::isolate_sql(&parties, &chats).map_err(case_err)?;
            psql(&sql).map_err(|e| case_err(format!("isolate: {e}")))?;
        }
        if let Some(name) = &g.no_prior_trade_for {
            let rows = seed::int_rows(&psql(&seed::party_trades_sql(name).map_err(case_err)?)
                .map_err(|e| case_err(format!("no_prior_trade_for: {e}")))?)
            .map_err(case_err)?;
            match rows.as_slice() {
                [r] if r.len() == 2 && r[0] >= 1 && r[1] == 0 => {}
                [r] if r.len() == 2 && r[0] == 0 => {
                    return Err(case_err(format!("no_prior_trade_for: no party {name:?}")));
                }
                [r] if r.len() == 2 => {
                    return Err(case_err(format!(
                        "no_prior_trade_for: {name:?} still has {} live trade(s)",
                        r[1]
                    )));
                }
                _ => return Err(case_err(format!("no_prior_trade_for: bad reply {rows:?}"))),
            }
        }
        for (name, rate) in &g.party_tds {
            let bp = corpus::tds_rate_bp(rate).map_err(case_err)?;
            let rows = seed::int_rows(
                &psql(&seed::set_tds_sql(name, bp).map_err(case_err)?)
                    .map_err(|e| case_err(format!("party_tds: {e}")))?,
            )
            .map_err(case_err)?;
            match rows.as_slice() {
                [] => return Err(case_err(format!("party_tds: no party {name:?}"))),
                rs if rs.iter().all(|r| r.as_slice() == [bp]) => {}
                rs => {
                    return Err(case_err(format!(
                        "party_tds: {name:?} reads back {rs:?}, want {bp} bp"
                    )));
                }
            }
        }
        if !g.seed_bars.is_empty() {
            self.seed_bars(p, &parties).map_err(case_err)?;
        }
        Ok(())
    }

    /// `seed_bars`: one UI buy trade for the first `seed.toml` supplier,
    /// dated a day before the case's first message, then the bars through
    /// `POST /v1/receipts` (weight = declared weight = `net_kg`). The brand
    /// is unique per call, so a rerun never hits the FR-102 duplicate bar
    /// key `(supplier, brand, bar_no)`.
    fn seed_bars(&mut self, p: &Prepared, parties: &[SeedParty]) -> Result<(), String> {
        let supplier = parties
            .iter()
            .find(|x| x.is_supplier())
            .ok_or("seed.toml has no supplier for the seed bars")?;
        let party = single_id(&psql(&seed::party_id_sql(&supplier.name)?)?, &supplier.name)?;
        let first_ts = p
            .messages
            .first()
            .and_then(corpus::msg_timestamp)
            .ok_or("first message has no payload.timestamp")?;
        let day_before = shift_days(first_ts, -1)?;
        self.clock
            .set(&day_before)
            .map_err(|e| format!("seed_bars clock: {e}"))?;
        let weights = p
            .given
            .seed_bars
            .iter()
            .map(|b| corpus::kg_to_e4(&b.net_kg))
            .collect::<Result<Vec<_>, _>>()?;
        let n = i64::try_from(weights.len()).map_err(|e| e.to_string())?;
        let core = self.core()?;
        let trade = core
            .book(&Booking {
                side: "buy",
                party,
                qty_e4: n * SEED_BAR_E4,
                mcx_paise: SEED_BUY_MCX_PAISE,
                premium_paise: SEED_BUY_PREMIUM_PAISE,
                promised_date: &day_before[..10],
            })
            .map_err(|e| format!("seed_bars buy trade: {}", e.0))?;
        let brand = format!("CR170 {}", self.fresh_id());
        let bars: Vec<String> = p
            .given
            .seed_bars
            .iter()
            .zip(&weights)
            .map(|(b, w)| {
                serde_json::json!({
                    "bar_no": b.bar_no,
                    "weight": {"value": w.to_string(), "unit_code": "kg"},
                    "brand": brand,
                    "declared_weight": {"value": w.to_string(), "unit_code": "kg"},
                })
                .to_string()
            })
            .collect();
        let body = format!(r#"{{"trade_id":{trade},"bars":[{}]}}"#, bars.join(","));
        core.ok("POST", "/v1/receipts", Some(&body))
            .map(|_| ())
            .map_err(|e| format!("seed_bars receipt: {}", e.0))
    }

    fn core(&self) -> Result<Core, String> {
        Ok(Core {
            addr: addrs::host_addr(addrs::CORE).ok_or("toolaah-core has no address")?,
            legal_entity_id: 0,
        })
    }

    /// `alloc_run_after`: `POST /v1/allotments/run` for the counterparty of
    /// the trades the case wrote, on the last message's UTC date, for their
    /// total packages. A case that wrote no trade is a [`RunError::Case`]
    /// ([`alloc_target`]), never a skipped run.
    fn alloc_run_after(&mut self, p: &Prepared) -> Result<(), RunError> {
        let case_err = |why: String| RunError::Case {
            id: p.case_id.clone(),
            why: format!("alloc_run_after: {why}"),
        };
        let last_ts = p
            .messages
            .last()
            .and_then(corpus::msg_timestamp)
            .ok_or_else(|| case_err("last message has no payload.timestamp".into()))?;
        let date = utc_date(last_ts).map_err(case_err)?;
        let rows = seed::int_rows(
            &psql(&seed::case_trade_parties_sql(&p.msg_ids).map_err(case_err)?).map_err(case_err)?,
        )
        .map_err(case_err)?;
        let (party, peti) = alloc_target(&rows).map_err(case_err)?;
        let core = self.core().map_err(case_err)?;
        let resp = core
            .allot_run(&date, party, peti)
            .map_err(|e| case_err(e.0))?;
        if !resp.is_success() {
            return Err(case_err(format!(
                "POST /v1/allotments/run -> {}: {}",
                resp.status,
                resp.body.chars().take(200).collect::<String>()
            )));
        }
        Ok(())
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
            let earlier = &p.msg_ids[..i.min(p.msg_ids.len())];
            let (timing, status, states) = self.replay_message(
                p,
                msg,
                &id,
                earlier,
                if i == last { expect } else { None },
            )?;
            out.timings.push(timing);
            out.bridge_statuses.push(status);
            out.claim_states.insert(id, states);
        }
        if p.given.alloc_run_after {
            self.alloc_run_after(p)?;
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
        earlier: &[String],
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

        if p.given.clock_from_msg_ts {
            let ts = corpus::msg_timestamp(msg).ok_or_else(|| RunError::Case {
                id: p.case_id.clone(),
                why: format!("message {id}: clock_from_msg_ts but no string payload.timestamp"),
            })?;
            sw.exclude(&mut excluded, || self.clock.set(ts))?;
        }
        let seq_before = sw.exclude(&mut excluded, || self.stub.last_seq())?;
        let hook = sw.exclude(&mut excluded, || self.stub.webhook(msg))?;
        timing.t[0] = Some(hook.t0_micros);
        let t0 = hook.t0_micros;

        let mut advanced: u64 = 0;
        // Real instant the fake clock was last brought level with (CR-187).
        let mut last_advance = sw.now();
        let mut grace: u32 = 0;
        let mut states;
        loop {
            // CR-192: only this message's own sends (see `attributable`).
            let sends: Vec<SendRecord> = sw
                .exclude(&mut excluded, || self.stub.sends_after(seq_before))?
                .into_iter()
                .filter(|s| relevant(s, p))
                .filter(|s| attributable(s, id, earlier, t0))
                .collect();
            if timing.t[7].is_none()
                && let Some(first) = first_reply(&sends, id, earlier, t0)
            {
                timing.t[7] = Some(first.received_at_micros);
                timing.fake_advance_ms = advanced;
            }
            states = sw.exclude(&mut excluded, || self.db.claim_states(id))?;
            let settled = (!states.is_empty() && states.iter().all(|s| s != "IN_PROGRESS"))
                || (states.is_empty() && advanced >= self.cfg.no_claim_settle_ms)
                || advanced >= self.cfg.max_fake_ms;
            if settled {
                if (satisfied(expect, &sends, timing.t[7].is_some()) && ask_sent(expect, &sends))
                    || grace >= self.cfg.grace_polls
                {
                    break;
                }
                grace += 1;
            } else {
                let phase = if timing.t[7].is_some() {
                    PollPhase::Replied
                } else if states.iter().any(|s| s == "IN_PROGRESS") {
                    PollPhase::InProgress
                } else {
                    PollPhase::NoClaim
                };
                let now = sw.now();
                let step =
                    timing::fake_step_ms(phase, now.saturating_sub(last_advance), self.cfg.step_ms);
                if step > 0 {
                    sw.exclude(&mut excluded, || self.clock.advance_ms(step))?;
                }
                last_advance = if phase == PollPhase::InProgress {
                    last_advance + Duration::from_millis(step)
                } else {
                    now
                };
                advanced += step;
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

/// 1e-4 kg of silver per peti (1 peti = 30 kg) for the seed buy trade.
pub const SEED_BAR_E4: i64 = 300_000;
/// MCX and premium of the seed buy trade (paise per kg; not checked).
pub const SEED_BUY_MCX_PAISE: i64 = 16_447_900;
pub const SEED_BUY_PREMIUM_PAISE: i64 = 10_000;

/// Runs one superuser `psql` batch on the stack primary.
fn psql(sql: &str) -> Result<String, String> {
    ops::run(&psql_cmd(sql)).map_err(|e| e.0)
}

fn single_id(out: &str, what: &str) -> Result<i64, String> {
    match seed::int_rows(out)?.as_slice() {
        [r] if r.len() == 1 && r[0] > 0 => Ok(r[0]),
        rows => Err(format!("party {what:?}: want one id, got {rows:?}")),
    }
}

/// The `(party, peti)` an `alloc_run_after` allots for, from the
/// `party|packages` rows of the case's trades: exactly one counterparty with
/// at least one package. No row (the case wrote no trade) is an error.
pub fn alloc_target(rows: &[Vec<i64>]) -> Result<(i64, i64), String> {
    let (party, peti) = match rows {
        [] => return Err("the case wrote no trade, so there is nothing to allot".into()),
        [r] if r.len() == 2 => (r[0], r[1]),
        _ => return Err(format!("want one counterparty for the case's trades, got {rows:?}")),
    };
    if peti < 1 {
        return Err(format!("the case's trades carry {peti} package(s)"));
    }
    Ok((party, peti))
}

/// The UTC date (`YYYY-MM-DD`) of an RFC 3339 timestamp.
pub fn utc_date(rfc3339: &str) -> Result<String, String> {
    shift_days(rfc3339, 0).map(|s| s[..10].to_string())
}

/// `rfc3339` moved by `days`, as RFC 3339 UTC with milliseconds.
pub fn shift_days(rfc3339: &str, days: i64) -> Result<String, String> {
    let us = timing::parse_iso_utc_micros(rfc3339)
        .ok_or_else(|| format!("{rfc3339:?} is not an RFC 3339 UTC timestamp"))?;
    let us = us
        .checked_add(days * 86_400_000_000)
        .and_then(|v| u64::try_from(v).ok())
        .ok_or_else(|| format!("{rfc3339:?} shifted by {days} day(s) is out of range"))?;
    Ok(ops::rfc3339_utc(UNIX_EPOCH + Duration::from_micros(us)))
}

/// True once every positive expectation is visible in the sends. With no
/// `expect` (a non-final message), true once any result send arrived.
pub fn satisfied(expect: Option<&Expect>, sends: &[SendRecord], has_result: bool) -> bool {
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

/// CR-192 feedback 1: the extra condition on a settled message's wait, on
/// top of [`satisfied`]. A final message with `asks > 0` and no `reply_re`
/// needs a text send among `sends` (the attributable ones), so its wait does
/// not end at the 👍 before the ask is sent (GC-03a). Any other message: true.
pub fn ask_sent(expect: Option<&Expect>, sends: &[SendRecord]) -> bool {
    let needs_text = expect.is_some_and(|e| e.asks > 0 && e.reply_re.is_none());
    !needs_text || sends.iter().any(|s| s.kind == "text")
}

/// CR-192 (D-672): may `s` count for the current message? A send that
/// targets an earlier message of the case never does. A send that targets
/// the current message always does. Any other send (chat digits only, or a
/// target outside the case) counts only from the current message's t0 on.
pub fn attributable(s: &SendRecord, current_id: &str, earlier_ids: &[String], t0_micros: i64) -> bool {
    let target = s.target_msg_id();
    if let Some(t) = target
        && earlier_ids.iter().any(|id| id == t)
    {
        return false;
    }
    if target == Some(current_id) {
        return true;
    }
    s.received_at_micros >= t0_micros
}

/// CR-192 (D-672): the current message's reply (t7), the first send in
/// arrival order that is [`attributable`] and is not a 👀 reaction.
pub fn first_reply<'a>(
    sends: &'a [SendRecord],
    current_id: &str,
    earlier_ids: &[String],
    t0_micros: i64,
) -> Option<&'a SendRecord> {
    sends
        .iter()
        .filter(|s| attributable(s, current_id, earlier_ids, t0_micros))
        .find(|s| !is_eyes(s))
}

/// A 👀 claim-ack reaction.
fn is_eyes(s: &SendRecord) -> bool {
    s.kind == "reaction" && s.emoji() == Some(EYES)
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

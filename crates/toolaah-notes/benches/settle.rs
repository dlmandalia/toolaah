//! U3.24 M38 settle bench (F3 / C-1, G7; 04-lld/05-delta-v027-budgets.md §4).
//!
//! Drives the real U2.27 [`Settle`] confirm through the `SettleService` port over in-file fakes
//! that count writes per table, inject G-VPS latency (profile `gvps`: a small local delay per
//! statement plus a COMMIT wait drawn from seeded RTT + fsync distributions) and stamp every
//! step by the port or store method called. Concurrent txns serialize on a shared `ledger_head`
//! (RT1 until COMMIT returns) and on the note series row (series lock until COMMIT returns).
//!
//! - `cargo test -p toolaah-notes --features bench --bench settle`: no `--bench` argument, so
//!   `main()` runs the self-test checks and prints `test <name> ... ok|FAILED`.
//! - `cargo bench -p toolaah-notes --features bench --bench settle -- --out <dir> ..`: bench
//!   mode; writes `settle.csv`, `burst.csv` and `outage.txt` for `ops/bench/settle/latency_gate.py`.
//!
//! The flags, profiles, columns and gates are documented in `ops/bench/settle/README.md`.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::float_arithmetic
)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::{Debug, Write as _};
use std::fs;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::{Pin, pin};
use std::process::ExitCode;
use std::sync::{Arc, Barrier, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use toolaah_notes::note::{LockedNote, NoteRecord, NoteStore, NumberRef, SeriesRow};
use toolaah_notes::settle::{
    AskState, ChainedEvent, ClaimRow, ClaimState, CutAsk, Cutter, DeliveryPost, Hash32, Head,
    Settle, SettleConfig, SettlePorts, SettleStore, TradeRow,
};
use toolaah_ports::{
    Clock, Db, Error, ErrorCode, IstDate, Mono, NewEvent, Note, NoteDirection, NoteFilter, NoteId,
    NoteKind, Setting, Settings, SettleService, Settlement, SettlementId, Source, Tx, UtcTime,
    WriteCtx,
};
use toolaah_types::{AskId, EventSeq, IssuerId, Money, PartyId, Qty, TradeId, Version};

// ---------------------------------------------------------------- clock and latency

/// Monotonic stamp for step timings.
// The bench measures real elapsed time; this is the one place it lifts the root clippy.toml
// time ban, as `toolaah_clock::SystemClock::new` does for the product.
#[allow(clippy::disallowed_methods)]
fn now() -> Instant {
    Instant::now()
}

/// Whole microseconds from `from` to `to`.
fn micros(from: Instant, to: Instant) -> u64 {
    u64::try_from(to.saturating_duration_since(from).as_micros()).unwrap_or(u64::MAX)
}

/// Milliseconds with 3 decimals.
fn ms(us: u64) -> String {
    format!("{}.{:03}", us / 1000, us % 1000)
}

/// Runs a future to completion on this thread. Every fake is ready at once (latency is a
/// blocking `std::thread::sleep`), so the loop polls once per await; the crate has no runtime.
fn run<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Profile {
    /// G-VPS limits injected into the fakes.
    Gvps,
    /// No injected delay.
    None,
}

#[derive(Clone, Copy, Debug)]
struct Limits {
    profile: Profile,
    rtt_p99_us: u64,
    fsync_p99_us: u64,
}

impl Limits {
    const fn gvps() -> Limits {
        Limits {
            profile: Profile::Gvps,
            rtt_p99_us: 40_000,
            fsync_p99_us: 10_000,
        }
    }
}

/// `gvps` local delay per statement, µs (budgets §1 local-sized steps; no VPS RTT).
const STMT_US: u64 = 100;
/// `gvps` extra local delay per row a statement touches (allocation rows), µs.
const ROW_US: u64 = 5;
/// Seed of the COMMIT wait draws.
const SEED: u64 = 0x5E77_1E24;
/// Knots of the RTT quantile function: (u in ppm, value in per-mille of the p99 flag).
const RTT_SHAPE: [(u64, u64); 5] = [
    (0, 50),
    (500_000, 150),
    (900_000, 400),
    (990_000, 1000),
    (1_000_000, 1250),
];
/// Knots of the fsync quantile function, same units.
const FSYNC_SHAPE: [(u64, u64); 5] = [
    (0, 50),
    (500_000, 150),
    (900_000, 400),
    (990_000, 1000),
    (1_000_000, 1500),
];

/// Piecewise-linear quantile: the value at `u_ppm` for a distribution whose p99 is `p99_us`.
/// At u = 990,000 ppm it is exactly `p99_us`.
fn quantile(shape: &[(u64, u64)], u_ppm: u64, p99_us: u64) -> u64 {
    for pair in shape.windows(2) {
        if let [(u0, v0), (u1, v1)] = pair
            && u_ppm <= *u1
        {
            let per_mille = v0 + (v1 - v0) * (u_ppm - u0) / (u1 - u0);
            return p99_us * per_mille / 1000;
        }
    }
    shape.last().map_or(0, |(_, v)| p99_us * v / 1000)
}

/// splitmix64.
fn next_u64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// One COMMIT wait draw, µs: RTT + fsync, each from its own quantile function.
fn commit_draw(rng: &mut u64, limits: &Limits) -> u64 {
    let rtt = quantile(&RTT_SHAPE, next_u64(rng) % 1_000_000, limits.rtt_p99_us);
    let fsync = quantile(&FSYNC_SHAPE, next_u64(rng) % 1_000_000, limits.fsync_p99_us);
    rtt + fsync
}

/// Nearest-rank percentile, `pct` in whole percent (index = ceil(pct * n / 100), 1-based).
fn nearest_rank(sorted: &[u64], pct: usize) -> Option<u64> {
    let rank = (pct * sorted.len()).div_ceil(100).max(1);
    sorted.get(rank - 1).copied()
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A row lock held across awaits by one txn (`FOR UPDATE` until COMMIT returns or rollback).
#[derive(Default)]
struct RowLock {
    held: Mutex<bool>,
    free: Condvar,
}

impl RowLock {
    fn acquire(&self) {
        let mut held = lock(&self.held);
        while *held {
            held = self.free.wait(held).unwrap_or_else(PoisonError::into_inner);
        }
        *held = true;
    }

    fn release(&self) {
        *lock(&self.held) = false;
        self.free.notify_one();
    }
}

/// What concurrent txns share: the latency profile, the COMMIT wait draws, `ledger_head` and
/// the note series row.
struct Lane {
    limits: Limits,
    rng: Mutex<u64>,
    head: RowLock,
    series: RowLock,
}

impl Lane {
    fn new(limits: Limits) -> Arc<Lane> {
        Arc::new(Lane {
            limits,
            rng: Mutex::new(SEED),
            head: RowLock::default(),
            series: RowLock::default(),
        })
    }

    /// One statement's local delay; `rows` adds the per-row part.
    fn statement(&self, rows: u64) {
        if self.limits.profile == Profile::Gvps {
            std::thread::sleep(Duration::from_micros(STMT_US + rows * ROW_US));
        }
    }

    /// COMMIT wait: VPS RTT + fsync (synchronous replication).
    fn commit_wait(&self) {
        if self.limits.profile == Profile::Gvps {
            let us = commit_draw(&mut lock(&self.rng), &self.limits);
            std::thread::sleep(Duration::from_micros(us));
        }
    }
}

// ---------------------------------------------------------------- step stamps

/// Settle steps in txn §2 order; a step starts at the first call of a method attributed to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    /// `Db::tx` (BEGIN).
    Pool,
    /// `claim_lock`.
    Fence,
    /// `trade_lock`, `stored`, `ask_state`.
    TradeF6,
    /// `Cutter::cut`.
    Alloc,
    /// `invoice_issuer` + `series_lock` before the settlement insert.
    Series,
    /// `settlement_insert` through `number_insert`.
    SettleCte,
    /// `ask_answer`.
    AskCas,
    /// `claim_done`.
    ClaimDone,
    /// `head_lock`.
    HeadRt1,
    /// `head_write`.
    HeadRt2,
    /// `Tx::commit`.
    Commit,
}

/// The stamps of the txn running on this thread.
#[derive(Default)]
struct Trace {
    /// First start of each step, ascending.
    starts: Vec<(Step, Instant)>,
    rt1: Option<(Instant, Instant)>,
    rt2: Option<(Instant, Instant)>,
    commit: Option<(Instant, Instant)>,
    series_lock: Option<Instant>,
    /// Statements issued from RT1 until COMMIT.
    head_stmts: u32,
    holds_head: bool,
    holds_series: bool,
}

thread_local! {
    static TRACE: RefCell<Trace> = RefCell::new(Trace::default());
}

/// Stamps the start of a call attributed to `step`; returns the stamp.
fn enter(step: Step) -> Instant {
    let t = now();
    TRACE.with_borrow_mut(|tr| {
        if tr.starts.last().is_none_or(|(s, _)| step > *s) {
            tr.starts.push((step, t));
        }
        if step != Step::Commit && (step == Step::HeadRt1 || tr.holds_head) {
            tr.head_stmts += 1;
        }
    });
    t
}

/// Releases the row locks this thread's txn holds (COMMIT return or rollback).
fn release_locks(lane: &Lane) {
    TRACE.with_borrow_mut(|tr| {
        if tr.holds_head {
            tr.holds_head = false;
            lane.head.release();
        }
        if tr.holds_series {
            tr.holds_series = false;
            lane.series.release();
        }
    });
}

/// Step order of the `settle.csv` step columns; each ends where the next step starts.
const STEP_COLUMNS: [Step; 8] = [
    Step::Pool,
    Step::Fence,
    Step::TradeF6,
    Step::Alloc,
    Step::Series,
    Step::SettleCte,
    Step::AskCas,
    Step::ClaimDone,
];

const SETTLE_HEADER: &str = "rep,config,txn,pool_ms,fence_ms,trade_f6_ms,alloc_ms,series_ms,settle_cte_ms,ask_cas_ms,claim_done_ms,head_rt1_ms,head_rt2_ms,under_head_ms,under_head_rts,commit_wait_ms,head_hold_ms,series_hold_ms,txn_ms";
const BURST_HEADER: &str = "rep,kind,ms";

/// The per-txn fields of one settle (budgets §4).
struct Fields {
    steps: [Option<u64>; 8],
    head_rt1: u64,
    head_rt2: u64,
    under_head: u64,
    under_head_rts: u32,
    commit_wait: u64,
    head_hold: u64,
    series_hold: u64,
    txn: u64,
}

impl Fields {
    fn from_trace(tr: &Trace) -> Result<Fields, String> {
        let start = |s: Step| tr.starts.iter().find(|(x, _)| *x == s).map(|(_, t)| *t);
        let mut steps = [None; 8];
        for (slot, step) in steps.iter_mut().zip(STEP_COLUMNS) {
            let next = tr.starts.iter().find(|(x, _)| *x > step).map(|(_, t)| *t);
            *slot = start(step).zip(next).map(|(a, b)| micros(a, b));
        }
        let (rt1_start, rt1_end) = tr.rt1.ok_or("no head RT1")?;
        let (rt2_start, rt2_end) = tr.rt2.ok_or("no head RT2")?;
        let (commit_start, commit_end) = tr.commit.ok_or("no COMMIT")?;
        let begin = start(Step::Pool).ok_or("no Db::tx")?;
        let series = tr.series_lock.ok_or("no series lock")?;
        let head_hold = micros(rt1_start, commit_end);
        let commit_wait = micros(commit_start, commit_end);
        Ok(Fields {
            steps,
            head_rt1: micros(rt1_start, rt1_end),
            head_rt2: micros(rt2_start, rt2_end),
            under_head: head_hold.saturating_sub(commit_wait),
            under_head_rts: tr.head_stmts,
            commit_wait,
            head_hold,
            series_hold: micros(series, commit_end),
            txn: micros(begin, commit_end),
        })
    }

    fn csv(&self, rep: u32, config: &str, txn: u32) -> String {
        let mut line = format!("{rep},{config},{txn}");
        for step in self.steps {
            let _ = write!(line, ",{}", step.map_or_else(|| "NA".to_owned(), ms));
        }
        let _ = write!(
            line,
            ",{},{},{},{},{},{},{},{}",
            ms(self.head_rt1),
            ms(self.head_rt2),
            ms(self.under_head),
            self.under_head_rts,
            ms(self.commit_wait),
            ms(self.head_hold),
            ms(self.series_hold),
            ms(self.txn)
        );
        line
    }
}

// ---------------------------------------------------------------- fakes

/// Tables whose write counts the outage checks read (the fakes also log `msg_claim`, `series`,
/// `trade` and `ledger_head` writes).
const COUNTED: [&str; 7] = [
    "settlement",
    "note",
    "note_number",
    "outbox",
    "event",
    "ask",
    "allocation",
];

/// A note series: issuer, kind and FY.
type SeriesKey = (IssuerId, NoteKind, String);

#[derive(Clone)]
struct Tables {
    trade: TradeRow,
    ask: AskState,
    cut: CutAsk,
    claim: ClaimRow,
    settlements: Vec<Settlement>,
    notes: Vec<NoteRecord>,
    numbers: Vec<(NumberRef, NoteId)>,
    /// `(id, note series key, next_no)`.
    series: Vec<(i64, SeriesKey, i32)>,
    events: Vec<ChainedEvent>,
    outbox: Vec<DeliveryPost>,
    head: Head,
    next_id: i64,
}

impl Tables {
    fn id(&mut self) -> i64 {
        self.next_id += 1;
        self.next_id
    }
}

struct State {
    committed: Tables,
    /// Copy of `committed` the open txn writes; `None` outside a txn.
    staged: Option<Tables>,
    /// Table of every write statement, in call order (not rolled back).
    writes: Vec<&'static str>,
    /// Outage hook: the next COMMIT returns 3006 HELD; `true` when the txn did persist.
    held_once: Option<bool>,
}

impl State {
    fn work(&mut self) -> &mut Tables {
        let committed = &self.committed;
        self.staged.get_or_insert_with(|| committed.clone())
    }

    fn write(&mut self, table: &'static str) -> &mut Tables {
        self.writes.push(table);
        self.work()
    }
}

/// One settle's rows (trade, ask, claim) plus the shared [`Lane`].
#[derive(Clone)]
struct World {
    state: Arc<Mutex<State>>,
    lane: Arc<Lane>,
    /// Allocation rows the qty-down covers.
    alloc_rows: u64,
}

impl World {
    fn writes_to(&self, table: &str) -> usize {
        lock(&self.state)
            .writes
            .iter()
            .filter(|t| **t == table)
            .count()
    }

    fn committed(&self) -> Tables {
        lock(&self.state).committed.clone()
    }
}

impl SettleStore for World {
    async fn ask_get(&self, _ask: AskId) -> Result<Option<CutAsk>, Error> {
        self.lane.statement(0);
        Ok(Some(lock(&self.state).committed.cut.clone()))
    }

    async fn trade_get(&self, _trade: TradeId) -> Result<Option<TradeRow>, Error> {
        Ok(Some(lock(&self.state).committed.trade.clone()))
    }

    async fn settlement_get(&self, id: SettlementId) -> Result<Option<Settlement>, Error> {
        Ok(self
            .committed()
            .settlements
            .into_iter()
            .find(|s| s.id == id))
    }

    async fn settlement_list(&self) -> Result<Vec<Settlement>, Error> {
        Ok(self.committed().settlements)
    }

    async fn claim_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        _key: &str,
    ) -> Result<Option<ClaimRow>, Error> {
        enter(Step::Fence);
        self.lane.statement(0);
        Ok(Some(lock(&self.state).work().claim))
    }

    async fn trade_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        _trade: TradeId,
    ) -> Result<Option<TradeRow>, Error> {
        enter(Step::TradeF6);
        self.lane.statement(0);
        Ok(Some(lock(&self.state).work().trade.clone()))
    }

    async fn stored(
        &self,
        _tx: &mut Box<dyn Tx>,
        ask: AskId,
    ) -> Result<Option<(Settlement, Option<Note>)>, Error> {
        enter(Step::TradeF6);
        self.lane.statement(0);
        let mut st = lock(&self.state);
        let t = st.work();
        Ok(t.settlements.iter().find(|s| s.ask_id == ask).map(|s| {
            let note = t
                .notes
                .iter()
                .find(|r| r.note.settlement_id == Some(s.id))
                .map(|r| r.note.clone());
            (s.clone(), note)
        }))
    }

    async fn ask_state(
        &self,
        _tx: &mut Box<dyn Tx>,
        _ask: AskId,
    ) -> Result<Option<AskState>, Error> {
        enter(Step::TradeF6);
        self.lane.statement(0);
        Ok(Some(lock(&self.state).work().ask))
    }

    async fn settlement_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        settlement: &Settlement,
    ) -> Result<SettlementId, Error> {
        enter(Step::SettleCte);
        self.lane.statement(0);
        let mut st = lock(&self.state);
        let t = st.write("settlement");
        // ask_id NOT NULL UNIQUE.
        if t.settlements.iter().any(|s| s.ask_id == settlement.ask_id) {
            return Err(Error::new(ErrorCode::Internal, "settlement_ask_id_key"));
        }
        let id = SettlementId::new(t.id());
        let mut row = settlement.clone();
        row.id = id;
        t.settlements.push(row);
        Ok(id)
    }

    async fn ask_answer(&self, _tx: &mut Box<dyn Tx>, _ask: AskId) -> Result<u64, Error> {
        enter(Step::AskCas);
        self.lane.statement(0);
        let mut st = lock(&self.state);
        let t = st.write("ask");
        if t.ask != AskState::Open {
            return Ok(0);
        }
        t.ask = AskState::Answered;
        Ok(1)
    }

    async fn claim_done(
        &self,
        _tx: &mut Box<dyn Tx>,
        _key: &str,
        attempt_id: i32,
        _settlement: SettlementId,
    ) -> Result<u64, Error> {
        enter(Step::ClaimDone);
        self.lane.statement(0);
        let mut st = lock(&self.state);
        let t = st.write("msg_claim");
        if t.claim.attempt_id != attempt_id || t.claim.state != ClaimState::InProgress {
            return Ok(0);
        }
        t.claim.state = ClaimState::Done;
        Ok(1)
    }

    async fn head_lock(&self, _tx: &mut Box<dyn Tx>) -> Result<Head, Error> {
        let start = enter(Step::HeadRt1);
        self.lane.head.acquire();
        TRACE.with_borrow_mut(|tr| tr.holds_head = true);
        self.lane.statement(0);
        let end = now();
        TRACE.with_borrow_mut(|tr| tr.rt1 = Some((start, end)));
        Ok(lock(&self.state).work().head)
    }

    async fn head_write(
        &self,
        _tx: &mut Box<dyn Tx>,
        events: &[ChainedEvent],
        post: &DeliveryPost,
    ) -> Result<(), Error> {
        let start = enter(Step::HeadRt2);
        self.lane.statement(0);
        {
            let mut st = lock(&self.state);
            for _ in events {
                st.writes.push("event");
            }
            st.writes.push("ledger_head");
            let t = st.write("outbox");
            if let Some(last) = events.last() {
                t.head = Head {
                    seq: last.seq,
                    hash: last.hash,
                };
            }
            t.events.extend_from_slice(events);
            t.outbox.push(post.clone());
        }
        let end = now();
        TRACE.with_borrow_mut(|tr| tr.rt2 = Some((start, end)));
        Ok(())
    }

    async fn ask_series_lock(&self, _tx: &mut Box<dyn Tx>) -> Result<SeriesRow, Error> {
        Err(Error::new(ErrorCode::Internal, "the bench runs no C-2"))
    }

    async fn ask_expire(&self, _tx: &mut Box<dyn Tx>, _ask: AskId) -> Result<u64, Error> {
        Err(Error::new(ErrorCode::Internal, "the bench runs no C-2"))
    }

    async fn ask_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        _q_no: &str,
        _ask: &CutAsk,
    ) -> Result<AskId, Error> {
        Err(Error::new(ErrorCode::Internal, "the bench runs no C-2"))
    }
}

/// M09 stand-in: allocation rows `FOR UPDATE`, then one set-based qty-down over `alloc_rows`.
impl Cutter for World {
    async fn cut(&self, _tx: &mut Box<dyn Tx>, _trade: TradeId, qty: Qty) -> Result<Qty, Error> {
        enter(Step::Alloc);
        self.lane.statement(self.alloc_rows);
        self.lane.statement(self.alloc_rows);
        let mut st = lock(&self.state);
        for _ in 0..self.alloc_rows {
            st.writes.push("allocation");
        }
        let t = st.write("trade");
        let left = Qty::from_e4(t.trade.qty.e4() - qty.e4());
        t.trade.qty = left;
        t.trade.version = Version::new(t.trade.version.get() + 1);
        Ok(left)
    }
}

impl NoteStore for World {
    async fn invoice_issuer(
        &self,
        _tx: &mut Box<dyn Tx>,
        _trade: TradeId,
    ) -> Result<Option<IssuerId>, Error> {
        enter(Step::Series);
        self.lane.statement(0);
        Ok(None)
    }

    async fn series_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        issuer: IssuerId,
        kind: NoteKind,
        fy: &str,
        seed_next: i32,
    ) -> Result<SeriesRow, Error> {
        let start = enter(Step::Series);
        if !TRACE.with_borrow(|tr| tr.holds_series) {
            self.lane.series.acquire();
            TRACE.with_borrow_mut(|tr| {
                tr.holds_series = true;
                tr.series_lock = Some(start);
            });
        }
        self.lane.statement(0);
        let mut st = lock(&self.state);
        let t = st.work();
        let key = (issuer, kind, fy.to_owned());
        if let Some((id, _, next_no)) = t.series.iter().find(|s| s.1 == key) {
            return Ok(SeriesRow {
                id: *id,
                next_no: *next_no,
            });
        }
        let id = t.id();
        t.series.push((id, key, seed_next));
        Ok(SeriesRow {
            id,
            next_no: seed_next,
        })
    }

    async fn series_advance(
        &self,
        _tx: &mut Box<dyn Tx>,
        series_id: i64,
        n: i32,
    ) -> Result<(), Error> {
        enter(Step::SettleCte);
        self.lane.statement(0);
        let mut st = lock(&self.state);
        let t = st.write("series");
        match t.series.iter_mut().find(|s| s.0 == series_id && s.2 == n) {
            Some(s) => {
                s.2 = n + 1;
                Ok(())
            }
            None => Err(Error::new(ErrorCode::SeriesConflict, "series moved")),
        }
    }

    async fn note_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        record: &NoteRecord,
    ) -> Result<NoteId, Error> {
        enter(Step::SettleCte);
        self.lane.statement(0);
        let mut st = lock(&self.state);
        let t = st.write("note");
        let id = NoteId::new(t.id());
        let mut row = record.clone();
        row.note.id = id;
        t.notes.push(row);
        Ok(id)
    }

    async fn number_insert(
        &self,
        _tx: &mut Box<dyn Tx>,
        number: NumberRef,
        note: NoteId,
    ) -> Result<(), Error> {
        enter(Step::SettleCte);
        self.lane.statement(0);
        let mut st = lock(&self.state);
        st.write("note_number").numbers.push((number, note));
        Ok(())
    }

    async fn note_lock(
        &self,
        _tx: &mut Box<dyn Tx>,
        _id: NoteId,
    ) -> Result<Option<LockedNote>, Error> {
        Err(Error::new(ErrorCode::Internal, "settle never edits a note"))
    }

    async fn note_supersede(&self, _tx: &mut Box<dyn Tx>, _id: NoteId) -> Result<u64, Error> {
        Err(Error::new(ErrorCode::Internal, "settle never edits a note"))
    }

    async fn max_rev(&self, _tx: &mut Box<dyn Tx>, _series_id: i64, _n: i32) -> Result<i16, Error> {
        Err(Error::new(ErrorCode::Internal, "settle never edits a note"))
    }

    async fn burn(&self, _tx: &mut Box<dyn Tx>, _series_id: i64, _n: i32) -> Result<u64, Error> {
        Err(Error::new(
            ErrorCode::Internal,
            "settle never cancels a note",
        ))
    }

    async fn note_get(&self, id: NoteId) -> Result<Option<NoteRecord>, Error> {
        Ok(self.committed().notes.into_iter().find(|r| r.note.id == id))
    }

    async fn note_list(&self, _filter: &NoteFilter) -> Result<Vec<NoteRecord>, Error> {
        Ok(self.committed().notes)
    }
}

/// Commits the staged tables after the COMMIT wait; dropping it without `commit` rolls back.
/// Either way the row locks are released.
struct FakeTx {
    world: World,
}

#[async_trait]
impl Tx for FakeTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        let start = enter(Step::Commit);
        self.world.lane.commit_wait();
        let held = {
            let mut st = lock(&self.world.state);
            let held = st.held_once.take();
            let staged = st.staged.take();
            if let Some(t) = staged
                && held != Some(false)
            {
                st.committed = t;
            }
            held
        };
        let end = now();
        TRACE.with_borrow_mut(|tr| tr.commit = Some((start, end)));
        release_locks(&self.world.lane);
        match held {
            Some(_) => Err(Error::new(ErrorCode::Held, "COMMIT wait not confirmed")),
            None => Ok(()),
        }
    }
}

impl Drop for FakeTx {
    fn drop(&mut self) {
        lock(&self.world.state).staged = None;
        release_locks(&self.world.lane);
    }
}

struct FakeDb {
    world: World,
    /// Outage hook: BEGIN returns 3001 QUORUM_LOST.
    quorum_lost: bool,
}

#[async_trait]
impl Db for FakeDb {
    async fn tx(&self) -> Result<Box<dyn Tx>, Error> {
        enter(Step::Pool);
        self.world.lane.statement(0);
        if self.quorum_lost {
            return Err(Error::new(ErrorCode::QuorumLost, "no sync standby ack"));
        }
        Ok(Box::new(FakeTx {
            world: self.world.clone(),
        }))
    }

    async fn quorum_probe(&self) -> Result<(), Error> {
        Ok(())
    }
}

/// Settings snapshot with `default_issuer` only; settle writes no setting.
struct FakeSettings;

#[async_trait]
impl Settings for FakeSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        match key {
            "default_issuer" => Ok(Setting::new(key, Version::INITIAL, "1".to_owned())),
            _ => Err(Error::new(ErrorCode::NotFound, "no such setting")),
        }
    }

    async fn set(
        &self,
        _ctx: &WriteCtx,
        _key: &str,
        _expected: Version,
        _value: String,
    ) -> Result<Setting, Error> {
        Err(Error::new(
            ErrorCode::Internal,
            "settle must not write settings",
        ))
    }
}

/// Fixed wall clock for the settlement date and FY (time is measured by [`now`] only).
struct FixedClock;

impl Clock for FixedClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(NOV_10)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(Duration::ZERO)
    }

    fn sleep_until(&self, _deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        Box::pin(std::future::ready(()))
    }
}

/// Deterministic stand-in for the ledger hash rule: mixes `prev`, `seq` and `action`.
fn bench_hash(prev: &Hash32, seq: EventSeq, event: &NewEvent) -> Result<Hash32, Error> {
    let mut h = *prev;
    let bytes = seq.get().to_be_bytes();
    for (i, b) in bytes.iter().chain(event.action.as_bytes()).enumerate() {
        if let Some(slot) = h.get_mut(i % 32) {
            *slot = slot.rotate_left(3) ^ b;
        }
    }
    Ok(h)
}

// ---------------------------------------------------------------- rig

/// 2026-11-10 11:30 IST (FY 26-27).
const NOV_10: i64 = 1_794_290_400_000_000;
const TRADE: TradeId = TradeId::new(100);
const ASK: AskId = AskId::new(500);
const KEY: &str = "answer-msg-1";
const CUT_SENDER_X: &str = "919800000001@s.whatsapp.net";
const CONFIRMER_Y: &str = "919800000002@s.whatsapp.net";

/// Kilograms as 1e-4 qty.
const fn kg(n: i64) -> Qty {
    Qty::from_e4(n * 10_000)
}

/// Rupees per kg as paise per kg.
const fn rs(n: i64) -> Money {
    Money::from_paise(n * 100)
}

/// GC-16: qty 35 kg, sell net 153752.
const GC16_QTY: Qty = kg(35);
const SELL_NET: Money = rs(153_752);
/// GC-16 buy-back: sq-off MCX 152000 + confirmed premium 739 = buyback net 152739.
const SQOFF_MCX: Money = rs(152_000);
const PREM_739: &str = "73900";
/// 35 x (153752 - 152739) = 35,455 receivable.
const GC16_AMOUNT: i64 = 35_455;

type Svc = Settle<World, World, World, fn(&Hash32, EventSeq, &NewEvent) -> Result<Hash32, Error>>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    /// BEGIN returns 3001 QUORUM_LOST.
    BeginQuorumLost,
    /// The first COMMIT returns 3006 HELD; `persisted` says whether that txn landed.
    CommitHeld {
        persisted: bool,
    },
}

struct Rig {
    world: World,
    svc: Svc,
}

/// A GC-16-shaped booking with an OPEN `settle_prem` ask and a live answer claim; the qty-down
/// covers `alloc_rows` allocation rows.
fn rig(lane: &Arc<Lane>, alloc_rows: u64, fault: Fault) -> Rig {
    let cut = CutAsk {
        trade: TRADE,
        trade_version: Version::new(3),
        party: PartyId::new(9),
        booking_serial: 42,
        qty: GC16_QTY,
        sell_net: SELL_NET,
        sqoff_mcx: Some(SQOFF_MCX),
        cut_msg_id: Some("cut-msg-1".to_owned()),
        cut_sender: CUT_SENDER_X.to_owned(),
        chat_jid: "bullion@g.us".to_owned(),
    };
    let tables = Tables {
        trade: TradeRow {
            version: Version::new(3),
            qty: GC16_QTY,
            party: PartyId::new(9),
            booking_serial: 42,
            sell_net: SELL_NET,
        },
        ask: AskState::Open,
        cut,
        claim: ClaimRow {
            attempt_id: 1,
            state: ClaimState::InProgress,
        },
        settlements: Vec::new(),
        notes: Vec::new(),
        numbers: Vec::new(),
        series: Vec::new(),
        events: Vec::new(),
        outbox: Vec::new(),
        head: Head {
            seq: EventSeq::new(0),
            hash: [0; 32],
        },
        next_id: 1000,
    };
    let world = World {
        state: Arc::new(Mutex::new(State {
            committed: tables,
            staged: None,
            writes: Vec::new(),
            held_once: match fault {
                Fault::CommitHeld { persisted } => Some(persisted),
                _ => None,
            },
        })),
        lane: lane.clone(),
        alloc_rows,
    };
    let ports = SettlePorts {
        db: Arc::new(FakeDb {
            world: world.clone(),
            quorum_lost: fault == Fault::BeginQuorumLost,
        }),
        settings: Arc::new(FakeSettings),
        clock: Arc::new(FixedClock),
    };
    let config = SettleConfig {
        bullion_jid: "bullion@g.us".to_owned(),
        delivery_jid: "delivery@g.us".to_owned(),
    };
    let hash: fn(&Hash32, EventSeq, &NewEvent) -> Result<Hash32, Error> = bench_hash;
    let svc = Settle::new(
        ports,
        world.clone(),
        world.clone(),
        world.clone(),
        hash,
        config,
    );
    Rig { world, svc }
}

impl Rig {
    /// Member Y confirms premium 739 through the `SettleService` port; the claim key is `KEY`.
    fn confirm(&self) -> Result<(Settlement, Option<Note>), Error> {
        let mut ctx = WriteCtx::new(Source::Wa, CONFIRMER_Y);
        ctx.msg_id = Some(KEY.to_owned());
        TRACE.with_borrow_mut(|tr| *tr = Trace::default());
        run(self.svc.confirm(&ctx, ASK, PREM_739.to_owned()))
    }

    /// One confirm and its stamps.
    fn timed(&self) -> Result<Fields, String> {
        self.confirm().map_err(|e| format!("confirm: {e:?}"))?;
        TRACE.with_borrow(Fields::from_trace)
    }
}

// ---------------------------------------------------------------- checks

fn expect_eq<T: PartialEq + Debug>(what: &str, got: T, want: T) -> Result<(), String> {
    if got == want {
        Ok(())
    } else {
        Err(format!("{what}: got {got:?}, want {want:?}"))
    }
}

/// 3001 QUORUM_LOST at BEGIN: the confirm returns 3001, 0 writes in every counted table, and the
/// ask stays OPEN (txn §5).
fn begin_outage(lane: &Arc<Lane>) -> Result<(), String> {
    let r = rig(lane, 1, Fault::BeginQuorumLost);
    let err = r
        .confirm()
        .err()
        .ok_or("confirm succeeded during a BEGIN outage")?;
    expect_eq("BEGIN outage error", err.code, ErrorCode::QuorumLost)?;
    for table in COUNTED {
        expect_eq(
            &format!("BEGIN outage writes to {table}"),
            r.world.writes_to(table),
            0,
        )?;
    }
    expect_eq(
        "ask after the BEGIN outage",
        r.world.committed().ask,
        AskState::Open,
    )
}

/// In-flight COMMIT -> 3006 HELD, then a retry with the same answer claim: exactly 1
/// settlement, 1 note and 1 note_number in total, whether the held txn persisted or not.
fn held_commit_retry(lane: &Arc<Lane>, persisted: bool) -> Result<(), String> {
    let r = rig(lane, 1, Fault::CommitHeld { persisted });
    let err = r.confirm().err().ok_or("the first COMMIT was not held")?;
    expect_eq("held COMMIT error", err.code, ErrorCode::Held)?;
    let (s, note) = r
        .confirm()
        .map_err(|e| format!("retry after 3006: {e:?}"))?;
    let t = r.world.committed();
    expect_eq("settlements after the 3006 retry", t.settlements.len(), 1)?;
    expect_eq("notes after the 3006 retry", t.notes.len(), 1)?;
    expect_eq("note_numbers after the 3006 retry", t.numbers.len(), 1)?;
    expect_eq("retry settlement amount", s.amount_rupee, GC16_AMOUNT)?;
    expect_eq(
        "retry note",
        note.map(|n| n.id),
        t.notes.first().map(|r| r.note.id),
    )
}

/// The outage configs as `outage.txt` lines.
fn outage_lines(lane: &Arc<Lane>) -> Vec<String> {
    let cases: [(&str, Result<(), String>); 3] = [
        ("begin_3001_zero_writes", begin_outage(lane)),
        ("commit_3006_persisted_retry", held_commit_retry(lane, true)),
        (
            "commit_3006_not_persisted_retry",
            held_commit_retry(lane, false),
        ),
    ];
    cases
        .into_iter()
        .map(|(name, r)| match r {
            Ok(()) => format!("PASS {name}"),
            Err(e) => format!("FAIL {name}: {e}"),
        })
        .collect()
}

/// AT-FR-126-a (GC-16) under bench conditions: the `gvps` profile at its default limits, n = 1;
/// then the two outage configs.
fn at_fr_126_a() -> Result<(), String> {
    let lane = Lane::new(Limits::gvps());
    let r = rig(&lane, 1, Fault::None);
    let (s, note) = r.confirm().map_err(|e| format!("confirm: {e:?}"))?;
    expect_eq("qty", s.qty, kg(35))?;
    expect_eq("sell net", s.sell_net, rs(153_752))?;
    expect_eq("buyback net", s.buyback_net, rs(152_739))?;
    expect_eq("diff per kg", s.diff_per_kg, rs(153_752 - 152_739))?;
    expect_eq("amount", s.amount_rupee, 35_455)?;
    let note = note.ok_or("no note issued")?;
    expect_eq("note kind", note.kind, NoteKind::Dn)?;
    expect_eq("note direction", note.direction, NoteDirection::Receivable)?;
    expect_eq("note amount", note.amount_rupee, 35_455)?;
    expect_eq("note settlement", note.settlement_id, Some(s.id))?;
    let t = r.world.committed();
    expect_eq("settlements", t.settlements.len(), 1)?;
    expect_eq("note_numbers", t.numbers.len(), 1)?;
    TRACE.with_borrow(Fields::from_trace)?;

    // Outage: 3001 at BEGIN writes nothing; 3006 HELD then a retry settles exactly once.
    begin_outage(&lane)?;
    held_commit_retry(&lane, true)?;
    held_commit_retry(&lane, false)
}

/// The gate script the wrappers call: `ops/bench/common/latency_gate.py` when U2.18 ships one,
/// else the settle-local copy.
fn gate_script(root: &Path) -> PathBuf {
    let common = root.join("ops/bench/common/latency_gate.py");
    if common.is_file() {
        common
    } else {
        root.join("ops/bench/settle/latency_gate.py")
    }
}

fn repo_root() -> PathBuf {
    // Runtime path: a shared CARGO_TARGET_DIR can reuse a binary built in another worktree,
    // so env!("CARGO_MANIFEST_DIR") may point at a stale directory (ADR-024 R9).
    std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
        .join("../..")
}

fn settle_bench_gate_scripts_exist() -> Result<(), String> {
    let root = repo_root();
    let gate = gate_script(&root);
    for path in [
        root.join("ops/bench/settle/run.sh"),
        root.join("ops/bench/settle/run.ps1"),
        root.join("ops/bench/settle/README.md"),
        gate.clone(),
    ] {
        if !path.is_file() {
            return Err(format!("{} is missing", path.display()));
        }
    }
    let text = fs::read_to_string(&gate).map_err(|e| format!("{}: {e}", gate.display()))?;
    for limit in [
        "UNDER_HEAD_LIMIT_MS = 5\n",
        "HEAD_HOLD_LIMIT_MS = 60\n",
        "TXN_LIMIT_MS = 150\n",
        "SERIES_HOLD_LIMIT_MS = 75\n",
        "UI_SAVE_LIMIT_MS = 500\n",
        "MIN_REPS = 10\n",
    ] {
        if !text.replace('\r', "").contains(limit) {
            return Err(format!("{} lacks [{}]", gate.display(), limit.trim()));
        }
    }
    Ok(())
}

fn settle_bench_records_fields() -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("u324-settle-{}", std::process::id()));
    let opts = Opts {
        out: dir.clone(),
        limits: Limits {
            profile: Profile::None,
            ..Limits::gvps()
        },
        reps: 10,
        txns_per_rep: 3,
    };
    let result = bench(&opts).and_then(|()| records_fields_in(&dir));
    let _ = fs::remove_dir_all(&dir);
    result?;

    // The injected COMMIT wait parts have nearest-rank p99s at the flags, within 1 ms.
    let limits = Limits::gvps();
    let mut rng = SEED;
    for (name, shape, p99) in [
        ("rtt", &RTT_SHAPE, limits.rtt_p99_us),
        ("fsync", &FSYNC_SHAPE, limits.fsync_p99_us),
    ] {
        let mut draws: Vec<u64> = (0..100_000)
            .map(|_| quantile(shape, next_u64(&mut rng) % 1_000_000, p99))
            .collect();
        draws.sort_unstable();
        let got = nearest_rank(&draws, 99).ok_or("no draws")?;
        if got.abs_diff(p99) > 1000 {
            return Err(format!(
                "{name} p99 {got} us is not within 1 ms of {p99} us"
            ));
        }
    }
    Ok(())
}

fn records_fields_in(dir: &Path) -> Result<(), String> {
    let read = |name: &str| fs::read_to_string(dir.join(name)).map_err(|e| format!("{name}: {e}"));
    let settle = read("settle.csv")?;
    let mut lines = settle.lines();
    expect_eq("settle.csv header", lines.next(), Some(SETTLE_HEADER))?;
    let mut seen: HashMap<(String, String), usize> = HashMap::new();
    for line in lines {
        let cols: Vec<&str> = line.split(',').collect();
        let (Some(rep), Some(config), Some(rts)) = (cols.first(), cols.get(1), cols.get(14)) else {
            return Err(format!("short settle.csv row [{line}]"));
        };
        expect_eq(&format!("under_head_rts in [{line}]"), *rts, "2")?;
        *seen
            .entry(((*rep).to_owned(), (*config).to_owned()))
            .or_default() += 1;
    }
    for rep in 1..=10 {
        for config in ["single", "rev32"] {
            let n = seen
                .get(&(rep.to_string(), config.to_owned()))
                .copied()
                .unwrap_or(0);
            if n == 0 {
                return Err(format!("settle.csv has no {config} row for rep {rep}"));
            }
        }
    }
    let burst = read("burst.csv")?;
    let mut lines = burst.lines();
    expect_eq("burst.csv header", lines.next(), Some(BURST_HEADER))?;
    let rows: Vec<&str> = lines.collect();
    for rep in 1..=10 {
        let saves = rows
            .iter()
            .filter(|l| l.starts_with(&format!("{rep},ui_save,")))
            .count();
        expect_eq(&format!("ui_save rows in rep {rep}"), saves, 20)?;
    }
    let outage = read("outage.txt")?;
    expect_eq("outage lines", outage.lines().count(), 3)?;
    Ok(())
}

// ---------------------------------------------------------------- bench mode

struct Opts {
    out: PathBuf,
    limits: Limits,
    reps: u32,
    txns_per_rep: u32,
}

#[derive(Clone, Copy)]
enum Config {
    Single,
    Rev32,
    Burst,
}

impl Config {
    fn name(self) -> &'static str {
        match self {
            Config::Single => "single",
            Config::Rev32 => "rev32",
            Config::Burst => "burst",
        }
    }
}

/// F17 burst: 20 UI saves, 1 re-allot and 2 real settles start together on separate threads.
/// Saves and the re-allot are modelled writes that take `ledger_head` and pay the COMMIT wait.
fn burst(lane: &Arc<Lane>, rep: u32, out: &mut String) -> Result<(), String> {
    let kinds: Vec<&'static str> = std::iter::repeat_n("ui_save", 20)
        .chain(["reallot", "settle", "settle"])
        .collect();
    let gate = Barrier::new(kinds.len());
    let results: Vec<Result<(&str, u64), String>> = std::thread::scope(|s| {
        let handles: Vec<_> = kinds
            .iter()
            .map(|kind| {
                let gate = &gate;
                s.spawn(move || {
                    let rig = (*kind == "settle").then(|| rig(lane, 1, Fault::None));
                    gate.wait();
                    let start = now();
                    match &rig {
                        Some(r) => {
                            r.confirm().map_err(|e| format!("burst settle: {e:?}"))?;
                        }
                        None => modelled_write(lane, if *kind == "reallot" { 32 } else { 0 }),
                    }
                    Ok((*kind, micros(start, now())))
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().map_err(|_| "burst thread panicked".to_owned())?)
            .collect()
    });
    for r in results {
        let (kind, us) = r?;
        let _ = writeln!(out, "{rep},{kind},{}", ms(us));
    }
    Ok(())
}

/// A UI save (`rows` = 0) or re-allot (`rows` = 32): BEGIN, the business statements, then the
/// C-1 head (RT1 + RT2) and COMMIT under `ledger_head`.
fn modelled_write(lane: &Lane, rows: u64) {
    lane.statement(0);
    lane.statement(rows);
    lane.statement(rows);
    lane.head.acquire();
    lane.statement(0);
    lane.statement(0);
    lane.commit_wait();
    lane.head.release();
}

fn bench(opts: &Opts) -> Result<(), String> {
    let lane = Lane::new(opts.limits);
    let mut settle = format!("{SETTLE_HEADER}\n");
    let mut bursts = format!("{BURST_HEADER}\n");
    for rep in 1..=opts.reps {
        let mut order = [Config::Single, Config::Rev32, Config::Burst];
        let n = order.len();
        order.rotate_left(usize::try_from(rep).unwrap_or(0) % n);
        for config in order {
            match config {
                Config::Single | Config::Rev32 => {
                    let rows = if matches!(config, Config::Rev32) {
                        32
                    } else {
                        1
                    };
                    for txn in 1..=opts.txns_per_rep {
                        let fields = rig(&lane, rows, Fault::None).timed()?;
                        settle.push_str(&fields.csv(rep, config.name(), txn));
                        settle.push('\n');
                    }
                }
                Config::Burst => burst(&lane, rep, &mut bursts)?,
            }
        }
    }
    let mut outage = outage_lines(&lane).join("\n");
    outage.push('\n');
    fs::create_dir_all(&opts.out).map_err(|e| format!("{}: {e}", opts.out.display()))?;
    for (name, text) in [
        ("settle.csv", &settle),
        ("burst.csv", &bursts),
        ("outage.txt", &outage),
    ] {
        let path = opts.out.join(name);
        fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

const USAGE: &str = "usage: cargo bench -p toolaah-notes --features bench --bench settle -- --out <dir> [--profile gvps|none] [--reps N] [--txns-per-rep N] [--rtt-p99-ms N] [--fsync-p99-ms N]";

/// Bench-mode flags; `cargo bench` appends `--bench`.
fn parse(args: &[String]) -> Result<Opts, String> {
    let mut out = None;
    let mut limits = Limits::gvps();
    let mut reps = 10;
    let mut txns_per_rep = 100;
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        if flag == "--bench" {
            continue;
        }
        let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
        let number = || {
            value
                .parse::<u32>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or_else(|| format!("{flag} must be a whole number > 0, got {value}"))
        };
        match flag.as_str() {
            "--out" => out = Some(PathBuf::from(value)),
            "--profile" => {
                limits.profile = match value.as_str() {
                    "gvps" => Profile::Gvps,
                    "none" => Profile::None,
                    _ => return Err(format!("--profile must be gvps or none, got {value}")),
                }
            }
            "--reps" => reps = number()?,
            "--txns-per-rep" => txns_per_rep = number()?,
            "--rtt-p99-ms" => limits.rtt_p99_us = u64::from(number()?) * 1000,
            "--fsync-p99-ms" => limits.fsync_p99_us = u64::from(number()?) * 1000,
            _ => return Err(format!("unknown flag {flag}")),
        }
    }
    Ok(Opts {
        out: out.ok_or("--out is required")?,
        limits,
        reps,
        txns_per_rep,
    })
}

type Check = fn() -> Result<(), String>;

fn self_test() -> ExitCode {
    let checks: [(&str, Check); 3] = [
        ("AT-FR-126-a", at_fr_126_a),
        (
            "settle_bench_gate_scripts_exist",
            settle_bench_gate_scripts_exist,
        ),
        ("settle_bench_records_fields", settle_bench_records_fields),
    ];
    let mut failed = 0_u32;
    for (name, check) in checks {
        match check() {
            Ok(()) => println!("test {name} ... ok"),
            Err(e) => {
                println!("test {name} ... FAILED: {e}");
                failed += 1;
            }
        }
    }
    println!(
        "\nself-test: {} passed; {failed} failed",
        checks.len() - failed as usize
    );
    if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.iter().any(|a| a == "--bench") {
        return self_test();
    }
    let opts = match parse(&args) {
        Ok(opts) => opts,
        Err(e) => {
            eprintln!("settle bench: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match bench(&opts) {
        Ok(()) => {
            println!("settle bench: wrote {}", opts.out.display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("settle bench: {e}");
            ExitCode::FAILURE
        }
    }
}

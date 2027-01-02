//! U1.66 M26 `status_sse` tests: `StatusReader` over an in-memory `StatusStore` and the in-process
//! `SseHub` on a test clock (AT-FR-62-a, AT-NFR-2-a); CR-133 `StatusProvider` (`provider.rs`);
//! CR-153 `events` over an in-memory `EventStore` (`events.rs`); the CR-224 summary items and their
//! cursors (`cr224.rs`).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); the store double's
// signatures trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod at_fr_62;
mod at_nfr_2;
mod cr224;
mod errors;
mod events;
mod port;
mod provider;

use std::future::Future;
use std::pin::{Pin, pin};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_ports::{Clock, Error, IstDate, Mono, UtcTime};
use toolaah_read::status_sse::{
    CommodityPosition, DeskCounts, EventRow, EventStore, PositionRow, StatusStore, StatusSummary,
};
use toolaah_types::{TradeId, Version};

/// One `trade` row as the store double holds it; `void` rows are hidden like `v_trade_position` does.
#[derive(Clone, Debug)]
pub struct Seeded {
    pub row: PositionRow,
    pub void: bool,
}

struct MemState {
    rows: Vec<Seeded>,
    summary: StatusSummary,
    fail: Option<Error>,
    reads: usize,
    summaries: usize,
    writes: usize,
}

/// The summary of a database with no trades: gold `g` and silver `kg` at zero, desk counts zero.
pub fn empty_summary() -> StatusSummary {
    let zero = |code: &str, unit: &str| CommodityPosition {
        commodity_code: code.to_owned(),
        unit_code: unit.to_owned(),
        sales_pending: 0,
        purchases_pending: 0,
    };
    StatusSummary {
        gold: zero("gold", "g"),
        silver: zero("silver", "kg"),
        desk: DeskCounts {
            sales_count: 0,
            purchases_count: 0,
            awaiting_receipt_count: 0,
        },
    }
}

/// The three summary item texts of [`empty_summary`].
pub const EMPTY_SUMMARY_ITEMS: [&str; 3] = [
    r#"{"kind":"position","commodity_code":"gold","unit_code":"g","remaining_nominal":"0.0000","sales_nominal":"0.0000","purchases_nominal":"0.0000"}"#,
    r#"{"kind":"position","commodity_code":"silver","unit_code":"kg","remaining_nominal":"0.0000","sales_nominal":"0.0000","purchases_nominal":"0.0000"}"#,
    r#"{"kind":"desk","awaiting_receipt_count":0,"sales_count":0,"purchases_count":0}"#,
];

/// In-memory `v_trade_position`: rows ascending by `trade_id`, void trades filtered out, and a
/// set summary ([`empty_summary`] unless `with_summary`). Every call is counted (`reads`; the
/// summary calls also in `summaries`); the store has no write path, so `writes` stays at zero.
#[derive(Clone)]
pub struct MemStore {
    state: Arc<Mutex<MemState>>,
}

impl MemStore {
    pub fn new(mut rows: Vec<Seeded>) -> MemStore {
        rows.sort_by_key(|s| s.row.trade_id);
        MemStore {
            state: Arc::new(Mutex::new(MemState {
                rows,
                summary: empty_summary(),
                fail: None,
                reads: 0,
                summaries: 0,
                writes: 0,
            })),
        }
    }

    pub fn failing(err: Error) -> MemStore {
        let store = MemStore::new(Vec::new());
        store.state.lock().unwrap().fail = Some(err);
        store
    }

    pub fn with_summary(self, summary: StatusSummary) -> MemStore {
        self.state.lock().unwrap().summary = summary;
        self
    }

    pub fn summaries(&self) -> usize {
        self.state.lock().unwrap().summaries
    }

    pub fn reads(&self) -> usize {
        self.state.lock().unwrap().reads
    }

    pub fn writes(&self) -> usize {
        self.state.lock().unwrap().writes
    }
}

#[async_trait]
impl StatusStore for MemStore {
    async fn positions(
        &self,
        after: Option<TradeId>,
        limit: u16,
    ) -> Result<Vec<PositionRow>, Error> {
        let mut s = self.state.lock().unwrap();
        s.reads += 1;
        if let Some(e) = &s.fail {
            return Err(e.clone());
        }
        Ok(s.rows
            .iter()
            .filter(|r| !r.void)
            .filter(|r| after.is_none_or(|a| r.row.trade_id > a))
            .take(usize::from(limit))
            .map(|r| r.row.clone())
            .collect())
    }

    async fn summary(&self) -> Result<StatusSummary, Error> {
        let mut s = self.state.lock().unwrap();
        s.reads += 1;
        s.summaries += 1;
        if let Some(e) = &s.fail {
            return Err(e.clone());
        }
        Ok(s.summary.clone())
    }
}

/// One `EventStore::events` call: `(object_type, object_id, after_seq, limit)`.
pub type EventCall = (Option<String>, Option<String>, Option<i64>, u16);

/// In-memory `event` ledger: rows ascending by `seq`. Every call is recorded with its arguments.
#[derive(Clone, Default)]
pub struct MemEvents {
    rows: Arc<Vec<EventRow>>,
    calls: Arc<Mutex<Vec<EventCall>>>,
}

impl MemEvents {
    pub fn new(mut rows: Vec<EventRow>) -> MemEvents {
        rows.sort_by_key(|r| r.seq);
        MemEvents {
            rows: Arc::new(rows),
            calls: Arc::default(),
        }
    }

    pub fn calls(&self) -> Vec<EventCall> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl EventStore for MemEvents {
    async fn events(
        &self,
        object_type: Option<String>,
        object_id: Option<String>,
        after_seq: Option<i64>,
        limit: u16,
    ) -> Result<Vec<EventRow>, Error> {
        self.calls
            .lock()
            .unwrap()
            .push((object_type.clone(), object_id.clone(), after_seq, limit));
        Ok(self
            .rows
            .iter()
            .filter(|r| object_type.as_ref().is_none_or(|t| &r.object_type == t))
            .filter(|r| object_id.as_ref().is_none_or(|i| &r.object_id == i))
            .filter(|r| after_seq.is_none_or(|a| r.seq > a))
            .take(usize::from(limit))
            .cloned()
            .collect())
    }
}

/// A `ui` event by `u1` at version 1 with no `before` or `after`.
pub fn event(seq: i64, object_type: &str, object_id: &str, action: &str) -> EventRow {
    EventRow {
        seq,
        at: format!("2026-12-14T10:00:{seq:02}.000000Z"),
        actor: "u1".to_owned(),
        source: "ui".to_owned(),
        action: action.to_owned(),
        object_type: object_type.to_owned(),
        object_id: object_id.to_owned(),
        before: None,
        after: None,
        version: 1,
    }
}

/// A non-void row with `qty` and `delivered_qty`; `pending` and `status` follow `trade_delivery_v`.
pub fn row(id: i64, trade_ref: &str, qty: i64, delivered_qty: i64) -> Seeded {
    let pending = qty - delivered_qty;
    let status = if delivered_qty == 0 {
        "OPEN"
    } else if pending > 0 {
        "PART_DELIVERED"
    } else {
        "DELIVERED"
    };
    Seeded {
        row: PositionRow {
            trade_id: TradeId::new(id),
            trade_ref: trade_ref.to_owned(),
            version: Version::new(3),
            qty,
            delivered_qty,
            pending,
            status: status.to_owned(),
        },
        void: false,
    }
}

/// Minimal parse of a flat JSON object whose values are integers or strings: (key, raw value) pairs.
/// String values come back unescaped. `None` if the text is not such an object.
pub fn parse_flat_object(text: &str) -> Option<Vec<(String, String)>> {
    let mut chars = text.chars().peekable();
    let mut out = Vec::new();
    if chars.next()? != '{' {
        return None;
    }
    if chars.peek() == Some(&'}') {
        chars.next();
        return chars.next().is_none().then_some(out);
    }
    loop {
        if chars.next()? != '"' {
            return None;
        }
        let key = parse_str(&mut chars)?;
        if chars.next()? != ':' {
            return None;
        }
        let value = if chars.peek() == Some(&'"') {
            chars.next();
            parse_str(&mut chars)?
        } else {
            let mut num = String::new();
            while let Some(c) = chars.peek().copied() {
                if c == '-' || c.is_ascii_digit() {
                    num.push(c);
                    chars.next();
                } else {
                    break;
                }
            }
            num.parse::<i64>().ok()?;
            num
        };
        out.push((key, value));
        match chars.next()? {
            ',' => continue,
            '}' => return chars.next().is_none().then_some(out),
            _ => return None,
        }
    }
}

fn parse_str(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<String> {
    let mut s = String::new();
    loop {
        match chars.next()? {
            '"' => return Some(s),
            '\\' => match chars.next()? {
                '"' => s.push('"'),
                '\\' => s.push('\\'),
                '/' => s.push('/'),
                'n' => s.push('\n'),
                'r' => s.push('\r'),
                't' => s.push('\t'),
                'b' => s.push('\u{8}'),
                'f' => s.push('\u{c}'),
                'u' => {
                    let hex: String = (0..4).filter_map(|_| chars.next()).collect();
                    s.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
                }
                _ => return None,
            },
            c if u32::from(c) < 0x20 => return None,
            c => s.push(c),
        }
    }
}

/// Value of `key` in a parsed flat object.
pub fn field<'a>(obj: &'a [(String, String)], key: &str) -> Option<&'a str> {
    obj.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

struct ClockState {
    mono: Duration,
    sleepers: Vec<(Duration, Waker)>,
}

/// Test clock moved only by `advance`, monotonic at zero; clones share state (03-hld-test §4).
#[derive(Clone)]
pub struct TestClock {
    state: Arc<Mutex<ClockState>>,
}

impl Default for TestClock {
    fn default() -> TestClock {
        TestClock {
            state: Arc::new(Mutex::new(ClockState {
                mono: Duration::ZERO,
                sleepers: Vec::new(),
            })),
        }
    }
}

impl TestClock {
    pub fn advance(&self, d: Duration) {
        let due: Vec<Waker> = {
            let mut s = self.state.lock().unwrap();
            s.mono += d;
            let mono = s.mono;
            let (due, pending) = std::mem::take(&mut s.sleepers)
                .into_iter()
                .partition(|(deadline, _)| *deadline <= mono);
            s.sleepers = pending;
            due.into_iter().map(|(_, w)| w).collect()
        };
        for w in due {
            w.wake();
        }
    }
}

impl Clock for TestClock {
    fn now_utc(&self) -> UtcTime {
        UtcTime::from_unix_micros(0)
    }

    fn today_ist(&self) -> IstDate {
        IstDate::from_utc(self.now_utc())
    }

    fn monotonic(&self) -> Mono {
        Mono::from_duration(self.state.lock().unwrap().mono)
    }

    fn sleep_until(&self, deadline: Mono) -> Pin<Box<dyn Future<Output = ()> + Send + 'static>> {
        let state = Arc::clone(&self.state);
        let deadline = deadline.as_duration();
        Box::pin(std::future::poll_fn(move |cx| {
            let mut s = state.lock().unwrap();
            if s.mono >= deadline {
                Poll::Ready(())
            } else {
                s.sleepers.push((deadline, cx.waker().clone()));
                Poll::Pending
            }
        }))
    }
}

/// Polls a future once with a no-op waker.
pub fn poll_once<F: Future>(fut: F) -> Poll<F::Output> {
    let mut fut = pin!(fut);
    fut.as_mut().poll(&mut Context::from_waker(Waker::noop()))
}

/// Runs a future to completion by busy polling; store and ready hub futures finish at once.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

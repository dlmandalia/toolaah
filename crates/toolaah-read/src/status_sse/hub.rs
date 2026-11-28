//! In-process SSE fan-out of re-allot results (04-lld/00-contracts-api §4; 01-budgets-edge M26).
//!
//! The publisher never waits: each stream has a bounded queue and a full queue drops the event for
//! that stream only. The hub holds the last events of each trade with an open stream so a
//! reconnect with `Last-Event-ID` replays what it missed. No DB connection, no I/O.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::mpsc;
use toolaah_ports::{Clock, Error, ErrorCode, Mono, ReallotState};
use toolaah_types::{EventSeq, TradeId, Version};

/// Open stream cap; the next `subscribe` gets `BUSY` (04-lld/00-contracts-api §4 ASSUME).
pub const MAX_STREAMS: usize = 32;
/// Frames queued per stream before events are dropped for it.
pub const QUEUE_DEPTH: usize = 8;
/// Events held per trade with an open stream, for `Last-Event-ID` replay.
pub const REPLAY_DEPTH: usize = 8;
/// Heartbeat period on each open stream (04-lld/00-contracts-api §4).
pub const HEARTBEAT: Duration = Duration::from_secs(15);
/// Heartbeat comment frame (04-lld/00-contracts-api §4).
pub const PING_FRAME: &str = ": ping\n\n";
/// Largest frame; one SSE buffer (01-budgets-edge M26: 1 KB buffers).
pub const MAX_FRAME_BYTES: usize = 1024;

/// One open stream's sending side.
struct Sub {
    id: u64,
    tx: mpsc::Sender<String>,
}

/// Streams and replay history of one trade; present only while it has an open stream.
#[derive(Default)]
struct TradeSubs {
    subs: Vec<Sub>,
    history: VecDeque<(i64, String)>,
}

#[derive(Default)]
struct HubState {
    open: usize,
    next_id: u64,
    trades: HashMap<TradeId, TradeSubs>,
}

type Shared = Arc<Mutex<HubState>>;

fn lock(state: &Shared) -> MutexGuard<'_, HubState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Fan-out hub; clones share the same streams.
#[derive(Clone)]
pub struct SseHub {
    state: Shared,
    clock: Arc<dyn Clock>,
}

impl SseHub {
    /// Builds an empty hub; `clock` times the heartbeats.
    pub fn new(clock: Arc<dyn Clock>) -> SseHub {
        SseHub {
            state: Arc::new(Mutex::new(HubState::default())),
            clock,
        }
    }

    /// Sends one `reallot` frame to every open stream of `trade_id` without waiting; a stream
    /// whose queue is full misses it. `VALIDATION` for a state with no wire value.
    pub fn publish(
        &self,
        trade_id: TradeId,
        seq: EventSeq,
        state: ReallotState,
        version: Version,
    ) -> Result<(), Error> {
        let frame = reallot_frame(trade_id, seq, state, version)?;
        let mut hub = lock(&self.state);
        let Some(trade) = hub.trades.get_mut(&trade_id) else {
            return Ok(());
        };
        for sub in &trade.subs {
            // Full or closing queue: this stream misses the event; nobody waits.
            let _ = sub.tx.try_send(frame.clone());
        }
        if trade.history.len() == REPLAY_DEPTH {
            trade.history.pop_front();
        }
        trade.history.push_back((seq.get(), frame));
        Ok(())
    }

    /// Opens a stream of `trade_id`. With `last_event_id` `"<trade_id>:<seq>"` the held events
    /// after `seq` come first. `VALIDATION` for a malformed id or another trade's, `BUSY` at the
    /// stream cap; neither changes the hub.
    pub fn subscribe(
        &self,
        trade_id: TradeId,
        last_event_id: Option<&str>,
    ) -> Result<SseStream, Error> {
        let after = last_event_id
            .map(|id| parse_event_id(trade_id, id))
            .transpose()?;
        let mut hub = lock(&self.state);
        if hub.open >= MAX_STREAMS {
            return Err(Error::new(ErrorCode::Busy, "SSE stream cap reached"));
        }
        let (tx, rx) = mpsc::channel(QUEUE_DEPTH);
        let id = hub.next_id;
        hub.next_id = hub.next_id.wrapping_add(1);
        hub.open += 1;
        let trade = hub.trades.entry(trade_id).or_default();
        if let Some(after) = after {
            // History is at most REPLAY_DEPTH == QUEUE_DEPTH frames, so every one fits the queue.
            for (_, frame) in trade.history.iter().filter(|(seq, _)| *seq > after) {
                let _ = tx.try_send(frame.clone());
            }
        }
        trade.subs.push(Sub { id, tx });
        drop(hub);
        let next_ping = deadline_after(self.clock.monotonic());
        Ok(SseStream {
            state: Arc::clone(&self.state),
            clock: Arc::clone(&self.clock),
            trade_id,
            id,
            rx,
            next_ping,
        })
    }

    /// Number of open streams.
    pub fn open_streams(&self) -> usize {
        lock(&self.state).open
    }
}

/// One open SSE stream; dropping it frees its slot.
pub struct SseStream {
    state: Shared,
    clock: Arc<dyn Clock>,
    trade_id: TradeId,
    id: u64,
    rx: mpsc::Receiver<String>,
    next_ping: Mono,
}

impl SseStream {
    /// The next frame to write: a queued `reallot` frame, or `PING_FRAME` when a heartbeat is due.
    /// `None` once the hub is gone.
    pub async fn next_frame(&mut self) -> Option<String> {
        let ping = self.clock.sleep_until(self.next_ping);
        tokio::select! {
            biased;
            frame = self.rx.recv() => frame,
            () = ping => {
                self.next_ping = deadline_after(self.next_ping);
                Some(PING_FRAME.to_owned())
            }
        }
    }
}

impl Drop for SseStream {
    fn drop(&mut self) {
        let mut hub = lock(&self.state);
        hub.open = hub.open.saturating_sub(1);
        let emptied = match hub.trades.get_mut(&self.trade_id) {
            Some(trade) => {
                trade.subs.retain(|s| s.id != self.id);
                trade.subs.is_empty()
            }
            None => false,
        };
        if emptied {
            hub.trades.remove(&self.trade_id);
        }
    }
}

/// The heartbeat deadline one period after `from`.
fn deadline_after(from: Mono) -> Mono {
    from.checked_add(HEARTBEAT)
        .unwrap_or(Mono::from_duration(Duration::MAX))
}

/// The `reallot` frame, byte for byte as 04-lld/00-contracts-api §4.
fn reallot_frame(
    trade_id: TradeId,
    seq: EventSeq,
    state: ReallotState,
    version: Version,
) -> Result<String, Error> {
    let state = match state {
        ReallotState::Pending => "PENDING",
        ReallotState::Done => "DONE",
        _ => {
            return Err(Error::new(
                ErrorCode::Validation,
                "reallot_state has no wire value",
            ));
        }
    };
    let t = trade_id.get();
    let mut frame = String::with_capacity(160);
    // Writing to a String cannot fail; the widest frame is under MAX_FRAME_BYTES.
    let _ = write!(
        frame,
        "event: reallot\nid: {t}:{}\ndata: {{\"trade_id\":{t},\"reallot_state\":\"{state}\",\"version\":{}}}\nretry: 2000\n\n",
        seq.get(),
        version.get()
    );
    Ok(frame)
}

/// The seq in a `Last-Event-ID` of `trade_id`; `VALIDATION` if malformed or another trade's.
fn parse_event_id(trade_id: TradeId, id: &str) -> Result<i64, Error> {
    let invalid = || Error::new(ErrorCode::Validation, "malformed Last-Event-ID");
    let (trade, seq) = id.split_once(':').ok_or_else(invalid)?;
    let trade = canonical_i64(trade).ok_or_else(invalid)?;
    let seq = canonical_i64(seq).ok_or_else(invalid)?;
    if trade != trade_id.get() {
        return Err(Error::new(
            ErrorCode::Validation,
            "Last-Event-ID is for another trade",
        ));
    }
    Ok(seq)
}

/// `s` as an `i64` only if it is exactly how that number prints.
fn canonical_i64(s: &str) -> Option<i64> {
    let n: i64 = s.parse().ok()?;
    (n.to_string() == s).then_some(n)
}

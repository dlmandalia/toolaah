//! ORDER: 40
//! Worker `sse_hub`: the SSE fan-out hub behind `AppState.sse` (04-lld/02-w2-core-bin §2 `sse_hub`,
//! §4 "SSE fan-out"; 04-lld/00-contracts-api §4).
//!
//! - **Trigger.** `SseHub::publish` from other workers (`reallot`) and handlers.
//! - **DB class.** None; the hub holds no connection.
//! - **Concurrency.** At most [`MAX_CLIENTS`] subscribers; subscriber 33 gets 3004 `BUSY`.
//! - **Contract.** Each client has an `mpsc` queue of [`CLIENT_QUEUE`]. `publish` uses `try_send`
//!   and drops the event for a full or closed client; it never awaits a slow client, which recovers
//!   with `Last-Event-ID` replay (U2.09). Every event gets a `seq` from one hub-wide counter
//!   starting at 1, so seqs only go up on each topic, also after its history is evicted. The hub
//!   holds the last [`REPLAY_DEPTH`] events of each topic, with or without subscribers, for at most
//!   [`HISTORY_TOPICS`] topics; a new topic past that evicts the history of the topic published
//!   least recently. `subscribe(topic, after_seq)` (inherent [`Hub::subscribe_after`] and
//!   `state::SseHub::subscribe`) queues the held events with `seq > after_seq` and registers the
//!   client under one lock, so nothing is lost or sent twice between replay and live. The SSE route
//!   emits a heartbeat every [`HEARTBEAT`] and `retry:` [`RETRY_MS`].
//! - **Topic rule.** A trade's topic is its id as decimal text (`TradeId::get().to_string()`), as
//!   `workers/reallot.rs` publishes it. A frame's `id:` is `<trade_id>:<seq>`.
//!
//! [`spawn`] fills the `AppState.sse` slot and keeps the hub until shutdown.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use toolaah_ports::{Error, ErrorCode};

use crate::state::{self, AppState, Shutdown};

/// Subscriber cap (04-lld/02-w2-core-bin §2 `sse_hub`).
pub const MAX_CLIENTS: usize = 32;
/// Events queued per client before new ones are dropped for it.
pub const CLIENT_QUEUE: usize = 8;
/// Events held per topic for replay; at most [`CLIENT_QUEUE`] so a replay fits a new queue.
pub const REPLAY_DEPTH: usize = 8;
/// Topics that keep replay history; past it the least recently published topic loses its own.
pub const HISTORY_TOPICS: usize = 1024;
const _: () = assert!(REPLAY_DEPTH <= CLIENT_QUEUE);
/// Heartbeat period on each open stream.
pub const HEARTBEAT: Duration = Duration::from_secs(15);
/// Reconnect delay sent as `retry:`.
pub const RETRY_MS: u32 = 2000;

/// One published event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// Topic the event was published on.
    pub topic: String,
    /// Hub-wide seq, rising on every topic; the second half of the SSE `id`.
    pub seq: i64,
    /// SSE `event:` name.
    pub event: String,
    /// SSE `data:` payload.
    pub data: String,
}

struct Client {
    id: u64,
    topic: String,
    tx: mpsc::Sender<Event>,
}

#[derive(Default)]
struct Clients {
    next_id: u64,
    list: Vec<Client>,
    /// Last seq given out; 0 before the first publish.
    seq: i64,
    /// The last [`REPLAY_DEPTH`] events of at most [`HISTORY_TOPICS`] topics.
    history: HashMap<String, VecDeque<Event>>,
}

/// Fan-out hub; publishing never waits.
#[derive(Default)]
pub struct Hub {
    clients: Arc<Mutex<Clients>>,
}

fn lock(m: &Mutex<Clients>) -> MutexGuard<'_, Clients> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Hub {
    /// An empty hub.
    pub fn new() -> Hub {
        Hub::default()
    }

    /// Subscribes to live events of `topic`; 3004 `BUSY` once [`MAX_CLIENTS`] are open.
    pub fn subscribe(&self, topic: &str) -> Result<Subscription, Error> {
        self.subscribe_after(topic, None)
    }

    /// Subscribes to `topic`. With `Some(s)` the held events with `seq > s` come first, in seq
    /// order, then live ones; with `None` only live ones. 3004 `BUSY` once [`MAX_CLIENTS`] are open.
    pub fn subscribe_after(
        &self,
        topic: &str,
        after_seq: Option<i64>,
    ) -> Result<Subscription, Error> {
        let mut c = lock(&self.clients);
        if c.list.len() >= MAX_CLIENTS {
            return Err(Error::new(
                ErrorCode::Busy,
                format!("SSE hub is full ({MAX_CLIENTS} clients)"),
            ));
        }
        let (tx, rx) = mpsc::channel(CLIENT_QUEUE);
        if let (Some(after), Some(held)) = (after_seq, c.history.get(topic)) {
            // At most REPLAY_DEPTH <= CLIENT_QUEUE events, so every one fits the new queue.
            for e in held.iter().filter(|e| e.seq > after) {
                let _ = tx.try_send(e.clone());
            }
        }
        let id = c.next_id;
        c.next_id = c.next_id.wrapping_add(1);
        c.list.push(Client {
            id,
            topic: topic.to_owned(),
            tx,
        });
        Ok(Subscription {
            id,
            rx,
            clients: Arc::downgrade(&self.clients),
        })
    }

    /// Open subscribers.
    pub fn clients(&self) -> usize {
        lock(&self.clients).list.len()
    }
}

impl Clients {
    /// Holds `e` in its topic's history, evicting the least recently published topic when a new
    /// topic would pass [`HISTORY_TOPICS`].
    fn record(&mut self, e: Event) {
        if !self.history.contains_key(&e.topic) && self.history.len() >= HISTORY_TOPICS {
            let oldest = self
                .history
                .iter()
                .min_by_key(|(_, held)| held.back().map_or(0, |last| last.seq))
                .map(|(topic, _)| topic.clone());
            if let Some(oldest) = oldest {
                self.history.remove(&oldest);
            }
        }
        let held = self.history.entry(e.topic.clone()).or_default();
        if held.len() == REPLAY_DEPTH {
            held.pop_front();
        }
        held.push_back(e);
    }
}

impl state::SseHub for Hub {
    fn publish(&self, topic: &str, event: &str, data: &str) {
        let mut c = lock(&self.clients);
        c.list.retain(|client| !client.tx.is_closed());
        c.seq += 1;
        let e = Event {
            topic: topic.to_owned(),
            seq: c.seq,
            event: event.to_owned(),
            data: data.to_owned(),
        };
        for client in c.list.iter().filter(|client| client.topic == topic) {
            // Full: this client misses the event and replays it later; nobody waits.
            let _ = client.tx.try_send(e.clone());
        }
        c.record(e);
    }

    fn subscribe(&self, topic: &str, after_seq: Option<i64>) -> Result<Subscription, Error> {
        self.subscribe_after(topic, after_seq)
    }
}

/// One client's receiving side; dropping it frees its slot.
pub struct Subscription {
    id: u64,
    rx: mpsc::Receiver<Event>,
    clients: Weak<Mutex<Clients>>,
}

impl Subscription {
    /// The next event, waiting for one.
    pub async fn recv(&mut self) -> Option<Event> {
        self.rx.recv().await
    }

    /// The next queued event, if any.
    pub fn try_recv(&mut self) -> Option<Event> {
        self.rx.try_recv().ok()
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(clients) = self.clients.upgrade() {
            lock(&clients).list.retain(|c| c.id != self.id);
        }
    }
}

/// The registered worker: fills `AppState.sse` and holds the hub until shutdown.
pub fn spawn(s: &AppState, sd: Shutdown) -> JoinHandle<()> {
    let hub = Arc::new(Hub::new());
    if !s.set_sse(hub.clone()) {
        eprintln!("toolaah-core-bin: sse_hub: the sse slot was already set");
    }
    tokio::spawn(async move {
        sd.wait().await;
        drop(hub);
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use toolaah_clock::{FakeClock, UtcTime};
    use toolaah_ports::MockDb;

    use super::*;
    use crate::state::{BoxFut, FenceProbe, Mode, Mon, SseHub, Standby, StateBuilder};

    /// Every queued event of `sub` as `(seq, data)`.
    fn drain(sub: &mut Subscription) -> Vec<(i64, String)> {
        std::iter::from_fn(|| sub.try_recv())
            .map(|e| (e.seq, e.data))
            .collect()
    }

    /// Publishes `n` events `"<topic>-1"`.. on `topic` and returns their seqs, read live.
    fn publish_n(hub: &dyn SseHub, topic: &str, n: usize) -> Vec<i64> {
        let mut sub = hub.subscribe(topic, None).expect("slot");
        (1..=n)
            .map(|i| {
                hub.publish(topic, "reallot", &format!("{topic}-{i}"));
                sub.try_recv().expect("live event").seq
            })
            .collect()
    }

    #[test]
    fn sse_hub_seq_rises_per_topic_across_topics() {
        let hub = Hub::new();
        let a = publish_n(&hub, "7", 3);
        let b = publish_n(&hub, "8", 2);
        let a2 = publish_n(&hub, "7", 2);
        assert_eq!(a[0], 1, "seqs start at 1");
        for seqs in [&a, &b, &a2] {
            assert!(seqs.windows(2).all(|w| w[0] < w[1]), "{seqs:?}");
        }
        assert!(a2[0] > a[2], "topic 8 did not reset topic 7: {a:?} {a2:?}");
        assert!(b[0] > 0);
    }

    #[test]
    fn sse_hub_subscribe_after_replays_held_then_live() {
        let hub = Hub::new();
        let seqs = publish_n(&hub, "7", 5);
        hub.publish("8", "reallot", "other");
        let mut sub = hub.subscribe_after("7", Some(seqs[1])).unwrap();
        hub.publish("7", "reallot", "live");
        let got = drain(&mut sub);
        assert_eq!(got.len(), 4, "{got:?}");
        assert_eq!(
            got[..3],
            [
                (seqs[2], "7-3".to_owned()),
                (seqs[3], "7-4".to_owned()),
                (seqs[4], "7-5".to_owned()),
            ]
        );
        assert_eq!(got[3].1, "live");
        assert!(got[3].0 > seqs[4]);
    }

    #[test]
    fn sse_hub_subscribe_after_last_seq_gets_live_only() {
        let hub = Hub::new();
        let seqs = publish_n(&hub, "7", 3);
        let mut sub = hub.subscribe_after("7", Some(seqs[2])).unwrap();
        assert!(sub.try_recv().is_none(), "nothing to replay");
        hub.publish("7", "reallot", "live");
        let got = drain(&mut sub);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].1, "live");
        // `None` is live only too.
        let mut none = hub.subscribe_after("7", None).unwrap();
        assert!(none.try_recv().is_none());
    }

    #[test]
    fn sse_hub_replays_only_the_last_replay_depth() {
        let hub = Hub::new();
        let seqs = publish_n(&hub, "7", 10);
        let mut sub = hub.subscribe_after("7", Some(0)).unwrap();
        let got = drain(&mut sub);
        let want: Vec<(i64, String)> = (3..=10).map(|i| (seqs[i - 1], format!("7-{i}"))).collect();
        assert_eq!(REPLAY_DEPTH, 8);
        assert_eq!(got, want);
    }

    #[test]
    fn sse_hub_history_topics_bound_evicts_the_oldest() {
        let hub = Hub::new();
        hub.publish("0", "reallot", "first");
        let first = hub
            .subscribe_after("0", Some(0))
            .unwrap()
            .try_recv()
            .unwrap();
        for t in 1..HISTORY_TOPICS {
            hub.publish(&t.to_string(), "reallot", "x");
        }
        // Exactly HISTORY_TOPICS topics: topic 0 still replays.
        assert_eq!(
            drain(&mut hub.subscribe_after("0", Some(0)).unwrap()).len(),
            1
        );
        hub.publish(&HISTORY_TOPICS.to_string(), "reallot", "x");
        assert_eq!(HISTORY_TOPICS, 1024);
        assert!(
            drain(&mut hub.subscribe_after("0", Some(0)).unwrap()).is_empty(),
            "topic 0 lost its history"
        );
        assert_eq!(
            drain(&mut hub.subscribe_after("1", Some(0)).unwrap()).len(),
            1,
            "topic 1 kept its history"
        );
        let again = publish_n(&hub, "0", 1);
        assert!(again[0] > first.seq, "{} > {}", again[0], first.seq);
    }

    #[test]
    fn sse_hub_trait_subscribe_replays() {
        let hub: Arc<dyn SseHub> = Arc::new(Hub::new());
        let seqs = publish_n(hub.as_ref(), "7", 10);
        let mut sub = hub.subscribe("7", Some(seqs[6])).unwrap();
        hub.publish("7", "reallot", "live");
        let got: Vec<String> = drain(&mut sub).into_iter().map(|(_, d)| d).collect();
        assert_eq!(got, ["7-8", "7-9", "7-10", "live"]);
        drop(sub);
        let mut sub = hub.subscribe("7", Some(0)).unwrap();
        assert_eq!(drain(&mut sub).len(), REPLAY_DEPTH);
    }

    #[test]
    fn sse_hub_subscribe_keeps_the_client_cap() {
        let hub = Hub::new();
        let subs: Vec<_> = (0..MAX_CLIENTS)
            .map(|_| hub.subscribe_after("7", Some(0)).unwrap())
            .collect();
        let refused = SseHub::subscribe(&hub, "7", Some(0)).err().unwrap();
        assert_eq!(refused.code, ErrorCode::Busy);
        drop(subs);
        assert_eq!(hub.clients(), 0);
    }

    struct NoMon;

    impl Mon for NoMon {
        fn fence_probe(&self) -> BoxFut<'_, FenceProbe> {
            Box::pin(async {
                Ok(FenceProbe {
                    read_only: false,
                    wal_end: 0,
                    standby_flush: None,
                })
            })
        }

        fn current_wal_lsn(&self) -> BoxFut<'_, u64> {
            Box::pin(async { Ok(0) })
        }

        fn standbys(&self) -> BoxFut<'_, Vec<Standby>> {
            Box::pin(async { Ok(Vec::new()) })
        }
    }

    #[test]
    fn sse_hub_app_state_subscribe_pass_through() {
        let clock = Arc::new(FakeClock::new(UtcTime::from_unix_micros(0)));
        let s = StateBuilder::new(clock, Arc::new(MockDb::new()), Arc::new(NoMon))
            .build(Mode::Test)
            .unwrap();
        let empty = s.subscribe("7", Some(0)).err().unwrap();
        assert_eq!(empty.code, ErrorCode::Busy);
        s.publish("7", "reallot", "dropped");

        assert!(s.set_sse(Arc::new(Hub::new())));
        s.publish("7", "reallot", "a");
        s.publish("7", "reallot", "b");
        let mut sub = s.subscribe("7", Some(0)).unwrap();
        let got: Vec<String> = drain(&mut sub).into_iter().map(|(_, d)| d).collect();
        assert_eq!(got, ["a", "b"]);
    }
}

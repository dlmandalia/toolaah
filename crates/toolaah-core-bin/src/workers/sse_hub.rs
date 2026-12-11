//! ORDER: 40
//! Worker `sse_hub`: the SSE fan-out hub behind `AppState.sse` (04-lld/02-w2-core-bin §2 `sse_hub`,
//! §4 "SSE fan-out"; 04-lld/00-contracts-api §4).
//!
//! - **Trigger.** `SseHub::publish` from other workers (`reallot`) and handlers.
//! - **DB class.** None; the hub holds no connection.
//! - **Concurrency.** At most [`MAX_CLIENTS`] subscribers; subscriber 33 gets 3004 `BUSY`.
//! - **Contract.** Each client has an `mpsc` queue of [`CLIENT_QUEUE`]. `publish` uses `try_send`
//!   and drops the event for a full or closed client; it never awaits a slow client, which recovers
//!   with `Last-Event-ID` replay (U2.09). The SSE route emits a heartbeat every [`HEARTBEAT`] and
//!   `retry:` [`RETRY_MS`].
//!
//! [`spawn`] fills the `AppState.sse` slot and keeps the hub until shutdown.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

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
/// Heartbeat period on each open stream.
pub const HEARTBEAT: Duration = Duration::from_secs(15);
/// Reconnect delay sent as `retry:`.
pub const RETRY_MS: u32 = 2000;

/// One published event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// Topic the event was published on.
    pub topic: String,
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

    /// Subscribes to `topic`; 3004 `BUSY` once [`MAX_CLIENTS`] are open.
    pub fn subscribe(&self, topic: &str) -> Result<Subscription, Error> {
        let mut c = lock(&self.clients);
        if c.list.len() >= MAX_CLIENTS {
            return Err(Error::new(
                ErrorCode::Busy,
                format!("SSE hub is full ({MAX_CLIENTS} clients)"),
            ));
        }
        let (tx, rx) = mpsc::channel(CLIENT_QUEUE);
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

impl state::SseHub for Hub {
    fn publish(&self, topic: &str, event: &str, data: &str) {
        let mut c = lock(&self.clients);
        c.list.retain(|client| !client.tx.is_closed());
        for client in c.list.iter().filter(|client| client.topic == topic) {
            // Full: this client misses the event and replays it later; nobody waits.
            let _ = client.tx.try_send(Event {
                topic: topic.to_owned(),
                event: event.to_owned(),
                data: data.to_owned(),
            });
        }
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

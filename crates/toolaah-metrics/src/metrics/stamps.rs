//! CR-179 (D-659): the stamp book, the pending latency points core joins in process before it
//! writes one `metric_latency` row. sql/0013 has no message or trade key, so the points of one WA
//! message, one outbox reply and one UI save are held here by key until the row can be written.
//!
//! - Per WA msg id: t2, t3, t4 and whether the message is a file.
//! - Per WA outbox id: the msg id it replies to, t5, then t6.
//! - Per (trade id, version): the save's t_commit.
//!
//! Each map drops an entry older than [`STAMP_MAX_AGE`] on the monotonic clock (measured from the
//! entry's first stamp) and holds at most [`STAMP_CAP`] entries, oldest evicted first. Every call
//! takes `now` (a `Clock::monotonic` reading) and prunes first. No I/O and no async: one
//! `std::sync::Mutex` per book. [`STAMPS`] is the one process-wide book; tests build their own.
//! [`mono_micros`] and [`utc_micros`] turn the clock types into the i64 µs of sql/0013; an overflow
//! is `None`, never a panic.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hash;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::Duration;

use toolaah_ports::{Mono, UtcTime};
use toolaah_types::{OutboxId, TradeId, Version};

/// An entry older than this is dropped (above the 62.85 s outbox lease).
pub const STAMP_MAX_AGE: Duration = Duration::from_secs(120);
/// Most entries each map holds; the oldest goes first.
pub const STAMP_CAP: usize = 4096;

/// `m` as i64 µs since the clock's origin; `None` past the i64 range.
pub fn mono_micros(m: Mono) -> Option<i64> {
    i64::try_from(m.as_duration().as_micros()).ok()
}

/// `t` as i64 µs since the Unix epoch (`UtcTime::unix_micros`, already i64).
pub fn utc_micros(t: UtcTime) -> Option<i64> {
    Some(t.unix_micros())
}

/// The core points of one WA message.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MsgStamps {
    /// Core received the message (`WaFlow::inbound` entry).
    pub t2: Option<Mono>,
    /// Parse done (`WaFlow::inbound` returned `Accepted`).
    pub t3: Option<Mono>,
    /// AI out (`AiAdapter::extract` returned); `None` when no AI call was made.
    pub t4: Option<Mono>,
    /// The message carries a file (`media_ref`).
    pub file: bool,
}

/// The core points of one WA outbox reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplyStamps {
    /// The WA msg id the reply answers (`reply_to`).
    pub msg_id: String,
    /// The reply was enqueued.
    pub t5: Mono,
    /// The reply was handed to the bridge; `None` until then.
    pub t6: Option<Mono>,
}

/// One key's value and when it was first stamped.
struct Slot<V> {
    seq: u64,
    at: Mono,
    value: V,
}

/// A bounded map: insertion order in `order`, values in `items`.
struct Aged<K, V> {
    next: u64,
    order: BTreeMap<u64, K>,
    items: HashMap<K, Slot<V>>,
}

impl<K: Clone + Eq + Hash, V> Aged<K, V> {
    fn new() -> Aged<K, V> {
        Aged {
            next: 0,
            order: BTreeMap::new(),
            items: HashMap::new(),
        }
    }

    /// Drops every entry first stamped more than [`STAMP_MAX_AGE`] before `now`.
    fn prune(&mut self, now: Mono) {
        while let Some((&seq, key)) = self.order.first_key_value() {
            let old = self.items.get(key).is_none_or(|slot| {
                now.as_duration().saturating_sub(slot.at.as_duration()) > STAMP_MAX_AGE
            });
            if !old {
                break;
            }
            if let Some(key) = self.order.remove(&seq) {
                self.items.remove(&key);
            }
        }
    }

    /// The value under `key`, made with `make` at `now` when there is none (evicting the oldest
    /// entry when the map is full).
    fn entry(&mut self, key: K, now: Mono, make: impl FnOnce() -> V) -> &mut V {
        self.prune(now);
        if !self.items.contains_key(&key) {
            while self.items.len() >= STAMP_CAP {
                let Some((_, oldest)) = self.order.pop_first() else {
                    break;
                };
                self.items.remove(&oldest);
            }
        }
        let (next, order) = (&mut self.next, &mut self.order);
        let slot = self.items.entry(key.clone()).or_insert_with(|| {
            let seq = *next;
            *next = next.saturating_add(1);
            order.insert(seq, key);
            Slot {
                seq,
                at: now,
                value: make(),
            }
        });
        &mut slot.value
    }

    fn get_mut(&mut self, key: &K, now: Mono) -> Option<&mut V> {
        self.prune(now);
        self.items.get_mut(key).map(|slot| &mut slot.value)
    }

    fn take(&mut self, key: &K, now: Mono) -> Option<V> {
        self.prune(now);
        let slot = self.items.remove(key)?;
        self.order.remove(&slot.seq);
        Some(slot.value)
    }

    fn len(&self) -> usize {
        self.items.len()
    }
}

struct Maps {
    msgs: Aged<String, MsgStamps>,
    replies: Aged<OutboxId, ReplyStamps>,
    commits: Aged<(TradeId, Version), Mono>,
}

/// The pending latency points (module doc).
pub struct StampBook {
    maps: Mutex<Maps>,
}

impl Default for StampBook {
    fn default() -> StampBook {
        StampBook::new()
    }
}

impl StampBook {
    /// An empty book.
    pub fn new() -> StampBook {
        StampBook {
            maps: Mutex::new(Maps {
                msgs: Aged::new(),
                replies: Aged::new(),
                commits: Aged::new(),
            }),
        }
    }

    fn maps(&self) -> std::sync::MutexGuard<'_, Maps> {
        self.maps.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records t2, t3 and `file` for `msg_id` (a t4 already there is kept).
    pub fn wa_parsed(&self, msg_id: &str, t2: Mono, t3: Mono, file: bool) {
        let mut maps = self.maps();
        let m = maps.msgs.entry(msg_id.to_owned(), t3, MsgStamps::default);
        m.t2 = Some(t2);
        m.t3 = Some(t3);
        m.file = file;
    }

    /// Records t4 for `msg_id`.
    pub fn wa_ai(&self, msg_id: &str, t4: Mono) {
        let mut maps = self.maps();
        maps.msgs
            .entry(msg_id.to_owned(), t4, MsgStamps::default)
            .t4 = Some(t4);
    }

    /// Records outbox row `id` as the reply to `msg_id`, enqueued at `t5`.
    pub fn wa_reply(&self, id: OutboxId, msg_id: &str, t5: Mono) {
        let mut maps = self.maps();
        let reply = maps.replies.entry(id, t5, || ReplyStamps {
            msg_id: msg_id.to_owned(),
            t5,
            t6: None,
        });
        reply.msg_id = msg_id.to_owned();
        reply.t5 = t5;
    }

    /// Records t6 for outbox row `id` when it is in the book; true when it was.
    pub fn handed_out(&self, id: OutboxId, t6: Mono) -> bool {
        let mut maps = self.maps();
        match maps.replies.get_mut(&id, t6) {
            Some(reply) => {
                reply.t6 = Some(t6);
                true
            }
            None => false,
        }
    }

    /// Takes outbox row `id` and its message out of the book. `None` when the row is not in the
    /// book, or its message is not (already taken by an earlier ack, or dropped).
    pub fn take_reply(&self, id: OutboxId, now: Mono) -> Option<(ReplyStamps, MsgStamps)> {
        let mut maps = self.maps();
        let reply = maps.replies.take(&id, now)?;
        let msg = maps.msgs.take(&reply.msg_id, now)?;
        Some((reply, msg))
    }

    /// Records the save COMMIT of `trade` at `version`.
    pub fn saved(&self, trade: TradeId, version: Version, t_commit: Mono) {
        let mut maps = self.maps();
        *maps.commits.entry((trade, version), t_commit, || t_commit) = t_commit;
    }

    /// Takes the save COMMIT of `trade` at `version` out of the book.
    pub fn take_commit(&self, trade: TradeId, version: Version, now: Mono) -> Option<Mono> {
        self.maps().commits.take(&(trade, version), now)
    }

    /// Entries per map: (messages, replies, commits).
    pub fn len(&self) -> (usize, usize, usize) {
        let maps = self.maps();
        (maps.msgs.len(), maps.replies.len(), maps.commits.len())
    }

    /// True when every map is empty.
    pub fn is_empty(&self) -> bool {
        self.len() == (0, 0, 0)
    }
}

/// The process-wide book core-bin's decorators and the `reallot` worker share.
pub static STAMPS: LazyLock<Arc<StampBook>> = LazyLock::new(|| Arc::new(StampBook::new()));

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects
)]
mod tests {
    use super::*;

    fn at(ms: u64) -> Mono {
        Mono::from_duration(Duration::from_millis(ms))
    }

    #[test]
    fn mono_micros_converts_and_overflow_is_none() {
        assert_eq!(mono_micros(at(0)), Some(0));
        assert_eq!(mono_micros(at(1_500)), Some(1_500_000));
        assert_eq!(
            mono_micros(Mono::from_duration(Duration::from_micros(7))),
            Some(7)
        );
        let max = Duration::from_micros(i64::MAX as u64);
        assert_eq!(mono_micros(Mono::from_duration(max)), Some(i64::MAX));
        let past = max + Duration::from_micros(1);
        assert_eq!(mono_micros(Mono::from_duration(past)), None);
        assert_eq!(mono_micros(Mono::from_duration(Duration::MAX)), None);
    }

    #[test]
    fn utc_micros_is_unix_micros() {
        let t = UtcTime::from_unix_micros(1_765_000_000_123_456);
        assert_eq!(utc_micros(t), Some(1_765_000_000_123_456));
        assert_eq!(
            utc_micros(UtcTime::from_unix_micros(i64::MAX)),
            Some(i64::MAX)
        );
    }

    #[test]
    fn reply_joins_its_message_once() {
        let book = StampBook::new();
        book.wa_parsed("m1", at(1), at(2), false);
        book.wa_ai("m1", at(3));
        book.wa_reply(OutboxId::new(10), "m1", at(4));
        book.wa_reply(OutboxId::new(11), "m1", at(4));
        assert!(book.handed_out(OutboxId::new(10), at(5)));
        assert!(!book.handed_out(OutboxId::new(99), at(5)));
        let (reply, msg) = book.take_reply(OutboxId::new(10), at(6)).unwrap();
        assert_eq!(reply.msg_id, "m1");
        assert_eq!((reply.t5, reply.t6), (at(4), Some(at(5))));
        assert_eq!(
            msg,
            MsgStamps {
                t2: Some(at(1)),
                t3: Some(at(2)),
                t4: Some(at(3)),
                file: false
            }
        );
        assert!(book.take_reply(OutboxId::new(10), at(6)).is_none());
        assert!(
            book.take_reply(OutboxId::new(11), at(6)).is_none(),
            "the message was taken by the first ack"
        );
        assert!(book.is_empty());
    }

    #[test]
    fn commit_is_taken_once_per_trade_version() {
        let book = StampBook::new();
        book.saved(TradeId::new(7), Version::new(2), at(9));
        assert_eq!(
            book.take_commit(TradeId::new(7), Version::new(1), at(10)),
            None
        );
        assert_eq!(
            book.take_commit(TradeId::new(7), Version::new(2), at(10)),
            Some(at(9))
        );
        assert_eq!(
            book.take_commit(TradeId::new(7), Version::new(2), at(10)),
            None
        );
    }

    #[test]
    fn entries_older_than_120_s_are_dropped() {
        let book = StampBook::new();
        book.wa_parsed("old", at(0), at(0), false);
        book.wa_reply(OutboxId::new(1), "old", at(0));
        book.saved(TradeId::new(1), Version::new(1), at(0));
        let edge = at(120_000);
        assert_eq!(
            book.take_commit(TradeId::new(1), Version::new(1), edge),
            Some(at(0)),
            "exactly 120 s is kept"
        );
        book.saved(TradeId::new(1), Version::new(1), at(0));
        let late = at(120_001);
        assert!(!book.handed_out(OutboxId::new(1), late));
        assert!(book.take_reply(OutboxId::new(1), late).is_none());
        assert_eq!(
            book.take_commit(TradeId::new(1), Version::new(1), late),
            None
        );
        book.wa_parsed("new", at(120_001), at(120_001), true);
        assert_eq!(book.len(), (1, 0, 0), "the old message went too");
    }

    #[test]
    fn each_map_holds_at_most_4096_oldest_first() {
        let book = StampBook::new();
        for i in 0..=STAMP_CAP as i64 {
            book.saved(TradeId::new(i), Version::new(1), at(1));
            book.wa_reply(OutboxId::new(i), "m", at(1));
            book.wa_parsed(&format!("m{i}"), at(1), at(1), false);
        }
        assert_eq!(book.len(), (STAMP_CAP, STAMP_CAP, STAMP_CAP));
        assert_eq!(
            book.take_commit(TradeId::new(0), Version::new(1), at(1)),
            None
        );
        assert!(!book.handed_out(OutboxId::new(0), at(1)));
        assert!(book.handed_out(OutboxId::new(1), at(1)));
        assert_eq!(
            book.take_commit(TradeId::new(STAMP_CAP as i64), Version::new(1), at(1)),
            Some(at(1))
        );
        book.wa_reply(OutboxId::new(5_000), "m1", at(1));
        assert!(book.take_reply(OutboxId::new(5_000), at(1)).is_some());
        book.wa_reply(OutboxId::new(5_001), "m0", at(1));
        assert!(
            book.take_reply(OutboxId::new(5_001), at(1)).is_none(),
            "m0 was evicted"
        );
    }
}

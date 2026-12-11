//! G16 (04-lld/06-delta-v032-txn.md §2 G2, §4): a consumer whose wall clock is 300 ms ahead of core
//! and whose poll eats the lease never sends at or after `claim_until`. The G2 rule is written
//! test-side (the real consumers are the TS bridge and M17): deadline = receipt monotonic +
//! `lease_ms_left` - 2 s; drop, not send, at or after it.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use toolaah_clock::{Clock, FakeClock, UtcTime};
use toolaah_outbox::handoff::{GateState, GatedDeliver, GatedRow, HANDOFF_LEASE};
use toolaah_ports::Error;
use toolaah_types::OutboxId;

use crate::{DM, MON_0000_IST, Pull, Rig, at, pid, rig, wa_row};

/// G2 poll transit + GOWA margin.
const MARGIN: Duration = Duration::from_secs(2);
/// Consumer wall-clock skew ahead of core.
const SKEW: Duration = Duration::from_millis(300);

/// Consumer applying the G2 deadline rule on its own (skewed) clock.
struct G2Consumer {
    /// The consumer's clock: wall time skewed from core; only its monotonic reading is used.
    own: FakeClock,
    /// The core clock, read only to record when a send happened.
    core: FakeClock,
    /// Time between receipt and the send attempt (poll + transit).
    poll: Duration,
    lease_ms_left: Mutex<Vec<u64>>,
    sends: Mutex<Vec<(OutboxId, UtcTime)>>,
    drops: Mutex<usize>,
}

impl G2Consumer {
    fn new(core: &FakeClock, poll: Duration) -> G2Consumer {
        let skewed = core.now_utc().checked_add(SKEW).unwrap();
        G2Consumer {
            own: FakeClock::new(skewed),
            core: core.clone(),
            poll,
            lease_ms_left: Mutex::new(Vec::new()),
            sends: Mutex::new(Vec::new()),
            drops: Mutex::new(0),
        }
    }

    fn sends(&self) -> Vec<(OutboxId, UtcTime)> {
        self.sends
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn drops(&self) -> usize {
        *self.drops.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lease_ms_left(&self) -> Vec<u64> {
        self.lease_ms_left
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[async_trait]
impl GatedDeliver for G2Consumer {
    async fn deliver(&self, row: GatedRow) -> Result<(), Error> {
        let lease = Duration::from_millis(row.lease_ms_left());
        self.lease_ms_left
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(row.lease_ms_left());
        let deadline = self
            .own
            .monotonic()
            .checked_add(lease.saturating_sub(MARGIN))
            .unwrap();
        // The poll: both clocks move together.
        self.own.advance(self.poll);
        self.core.advance(self.poll);
        if self.own.monotonic() < deadline {
            self.sends
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((row.outbox_id(), self.core.now_utc()));
        } else {
            *self.drops.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        }
        Ok(())
    }
}

/// One gated row handed to a skewed consumer whose poll takes `poll`.
async fn run(poll: Duration) -> (Rig, G2Consumer) {
    let r = rig();
    r.clock.set(at(MON_0000_IST + 11 * 3_600));
    r.store.set_gate(GateState::Open, 2);
    r.store.set_switch(pid(5), true);
    r.store.seed_row(wa_row(1, DM, Some(5)));
    let consumer = G2Consumer::new(&r.clock, poll);
    assert_eq!(r.try_pull_to(&consumer, 1).await.unwrap(), Pull::Handed);
    (r, consumer)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn g16_skew_slow_poll_no_send_past_lease() {
    let lease_ms = u64::try_from(HANDOFF_LEASE.as_millis()).unwrap();
    let cases = [
        ("fast", Duration::from_secs(1), 1),
        (
            "slow-1.5s-left",
            HANDOFF_LEASE - Duration::from_millis(1_500),
            0,
        ),
        ("slow-2s-left", HANDOFF_LEASE - MARGIN, 0),
        ("slow-past-lease", HANDOFF_LEASE + Duration::from_secs(1), 0),
    ];
    for (name, poll, want) in cases {
        let (r, consumer) = run(poll).await;
        let claim_until = r.row(1).claim_until.unwrap();

        // The consumer's wall clock really is 300 ms ahead, yet the lease it got is relative.
        let skew_micros = consumer.own.now_utc().unix_micros() - r.clock.now_utc().unix_micros();
        assert_eq!(skew_micros, 300_000, "{name}");
        assert_eq!(consumer.lease_ms_left(), vec![lease_ms], "{name}");

        let sends = consumer.sends();
        for (_, sent_at) in &sends {
            assert!(
                *sent_at < claim_until,
                "{name}: send at or after claim_until"
            );
        }
        assert_eq!(sends.len(), want, "{name}");
        assert_eq!(consumer.drops(), 1 - want, "{name}");
        println!(
            "g16 case={name} skew=+{}ms poll_ms={} lease_ms_left={} sends={} drops={}",
            SKEW.as_millis(),
            poll.as_millis(),
            consumer.lease_ms_left()[0],
            sends.len(),
            consumer.drops()
        );
    }
}

//! G17 (04-lld/06-delta-v032-txn.md §2 expire txn, §4): a row held at Mon 23:59:59 IST with day end
//! `00:00` races, at Tue 00:00:00, `expire_held` against a UI release; exactly one CAS wins.
//! The release is U2.45's; its stand-in here is a `HELD_GATED -> NEW` CAS on `MemHandoffStore`:
//! take the held row's `FOR UPDATE` lock through `HandoffStore::expire`, write `NEW` through the
//! seed hook while holding it, then roll the txn back so its staged `HELD_EXPIRED` is discarded.

use std::sync::Arc;

use tokio::sync::Barrier;
use toolaah_outbox::handoff::{HandoffState, HandoffStore, MemHandoffStore};

use crate::{DAY, DM, MON_0000_IST, Pull, at, oid, ok_tx, pid, rig, wa_row};

const ITERATIONS: usize = 200;

/// Release contender: `HELD_GATED -> NEW` on row `id`; 1 when it won, 0 when it changed nothing.
async fn release(store: &MemHandoffStore, id: i64) -> usize {
    let mut tx = store.begin(ok_tx());
    if !store.expire(&mut tx, oid(id)).await.unwrap() {
        return 0;
    }
    // Widen the race window: the expirer may run here and must find the row locked.
    tokio::task::yield_now().await;
    let mut row = store.row(oid(id)).unwrap();
    row.state = HandoffState::New;
    row.held_at = None;
    store.seed_row(row);
    drop(tx);
    1
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn g17_cas_one_winner_at_trading_day_end() {
    let (mut expired_wins, mut released_wins) = (0usize, 0usize);
    for i in 0..ITERATIONS {
        let r = rig();
        r.store.set_trading_day_end("00:00");
        r.store.set_switch(pid(5), true);
        r.clock.set(at(MON_0000_IST + DAY - 1));
        r.store.seed_row(wa_row(1, DM, Some(5)));
        assert_eq!(r.pull(1).await, Pull::Held);
        r.clock.set(at(MON_0000_IST + DAY));

        let barrier = Arc::new(Barrier::new(2));
        let spawn_expirer = || {
            let (barrier, handoff) = (Arc::clone(&barrier), Arc::clone(&r.handoff));
            tokio::spawn(async move {
                barrier.wait().await;
                handoff.expire_held().await.unwrap()
            })
        };
        let spawn_releaser = || {
            let (barrier, store) = (Arc::clone(&barrier), Arc::clone(&r.store));
            tokio::spawn(async move {
                barrier.wait().await;
                release(&store, 1).await
            })
        };
        // Alternate the spawn order so each contender gets to arrive at the barrier last.
        let (expirer, releaser) = if i % 2 == 0 {
            let expirer = spawn_expirer();
            (expirer, spawn_releaser())
        } else {
            let releaser = spawn_releaser();
            (spawn_expirer(), releaser)
        };
        let expired = expirer.await.unwrap();
        let released = releaser.await.unwrap();

        let state = r.row(1).state;
        let events = r.ledger.count_for("outbox.expired", 1);
        assert_eq!(expired + released, 1, "iteration {i}: winners");
        if expired == 1 {
            assert_eq!(state, HandoffState::HeldExpired, "iteration {i}");
            assert_eq!(events, 1, "iteration {i}");
            expired_wins += 1;
        } else {
            assert_eq!(state, HandoffState::New, "iteration {i}");
            assert_eq!(events, 0, "iteration {i}");
            released_wins += 1;
        }
        assert_eq!(r.consumer.count(), 0, "iteration {i}");
        println!(
            "g17 iteration={i} winner={} expired={expired} released={released} state={state:?} expired_events={events}",
            if expired == 1 { "expire" } else { "release" }
        );
    }
    assert_eq!(expired_wins + released_wins, ITERATIONS);
    println!(
        "g17 iterations={ITERATIONS} one_winner={ITERATIONS} expire_wins={expired_wins} release_wins={released_wins} both=0 none=0"
    );
}

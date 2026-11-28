//! AT-NFR-16-a: N commits race for one bar; exactly one wins.

use std::sync::{Arc, Barrier};

use toolaah_ports::{Error, ErrorCode, Plan};

use crate::support::{FakeDb, SILVER, SILVER_PACKAGE, ctx, plan, run, snapshot, trade};

const RACERS: usize = 10;
const ROUNDS: usize = 20;

#[test]
fn commit_at_nfr_16_a() {
    for round in 0..ROUNDS {
        let snap = snapshot(
            &[trade(11, 501)],
            &[(101, 300_351, SILVER, SILVER_PACKAGE)],
            &[],
        );
        let db = FakeDb::new(&snap);
        // Every racer reads the bar as free before any of them saves.
        let barrier = Arc::new(Barrier::new(RACERS));
        let results: Vec<Result<Plan, Error>> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..RACERS)
                .map(|_| {
                    let mut conn = db.conn(snap.clone());
                    conn.barrier = Some(barrier.clone());
                    s.spawn(move || {
                        let rt = tokio::runtime::Builder::new_current_thread()
                            .build()
                            .unwrap();
                        let committer = conn.committer(Ok(plan(&[(101, 11, false)])));
                        rt.block_on(committer.commit(&ctx(), run(1)))
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });

        let wins: Vec<&Plan> = results.iter().filter_map(|r| r.as_ref().ok()).collect();
        assert_eq!(wins.len(), 1, "round {round}: exactly one winner");
        let losers: Vec<ErrorCode> = results
            .iter()
            .filter_map(|r| r.as_ref().err().map(|e| e.code))
            .collect();
        assert_eq!(
            losers,
            vec![ErrorCode::BarAllocated; RACERS - 1],
            "round {round}"
        );

        let committed = db.committed();
        assert_eq!(committed.live(101), 1, "round {round}: one live row");
        assert_eq!(committed.allocations.len(), 1, "round {round}");
        assert_eq!(
            committed.events.len(),
            1,
            "round {round}: only the winner's event"
        );
        let winner = committed.allocations.first().unwrap().id;
        assert_eq!(committed.excess.len(), 1, "round {round}");
        assert!(
            committed.excess.iter().all(|e| e.alloc_id == winner),
            "round {round}"
        );
        assert_eq!(db.held(), 0, "round {round}: every txn released its bars");
    }
}

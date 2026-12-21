//! R14 (data §3, `dest_jid` one JID one class), the first-CURRENT and confirm x100 races (table §4
//! rows 2 and 3) and the `pg_locks` lock order of the confirm/supersede and first-CURRENT txns
//! (row 7). Every attack, race txn and probed txn runs on a `db.app()` connection; fixtures and the
//! per-round invariant reads are on the owner.

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use sqlx::PgConnection;
use tokio::sync::Barrier;
use toolaah_docs::invoice::{CONFIRM_UI_PLAN, FIRST_CURRENT_PLAN, sql};

use crate::flow::{self, Confirm, Ctx, FirstCurrent, LockProbe, Pair};
use crate::harness::{exec, expect_err, received, run, scalar, seed_issuer};

const ROUNDS: usize = 100;

// ---- R14 ----------------------------------------------------------------------------------

/// `X` is the LKS group; with `with_y`, `Y` is the admin JID.
async fn seed_jids(su: &mut PgConnection, with_y: bool) {
    exec(
        su,
        "insert into dest_jid (jid, class, allowlist_version) values ('X', 'lks_group', 1)",
    )
    .await
    .unwrap();
    if with_y {
        exec(
            su,
            "insert into dest_jid (jid, class, allowlist_version) values ('Y', 'dipen_admin', 1)",
        )
        .await
        .unwrap();
    }
}

/// `X` again, in the other class, at the INSERT start version.
const INSERT_X_AS_ADMIN: &str =
    "insert into dest_jid (jid, class, allowlist_version) values ('X', 'dipen_admin', 1)";
/// Move the admin row `Y` onto `X`, with the version bump an UPDATE needs.
const MOVE_Y_ONTO_X: &str =
    "update dest_jid set jid = 'X', allowlist_version = allowlist_version + 1 where jid = 'Y'";

#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r14_insert_same_jid_other_class() {
    run("r14ins", |db| async move {
        seed_jids(&mut db.su().await, false).await;
        // Guard: 0207 `dest_jid (jid text primary key, ...)`; the T6 pin passes a version-1 INSERT.
        let res = exec(&mut db.app().await, INSERT_X_AS_ADMIN).await;
        expect_err(res, "23505", "dest_jid_pkey");
    })
    .await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r14_move_other_class_row_onto_jid() {
    run("r14mv", |db| async move {
        seed_jids(&mut db.su().await, true).await;
        // Guard: 0208 `trg_dest_jid_pin` (T6): an UPDATE keeps its jid; it fires before the PK.
        let res = exec(&mut db.app().await, MOVE_Y_ONTO_X).await;
        expect_err(res, "P0001", "toolaah:dest_jid_version");
    })
    .await;
}

#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn r14_one_class_after_both_attacks() {
    run("r14one", |db| async move {
        seed_jids(&mut db.su().await, true).await;
        let mut app = db.app().await;
        // 0207 primary key, then 0208 `trg_dest_jid_pin`, as in the two tests above.
        expect_err(
            exec(&mut app, INSERT_X_AS_ADMIN).await,
            "23505",
            "dest_jid_pkey",
        );
        expect_err(
            exec(&mut app, MOVE_Y_ONTO_X).await,
            "P0001",
            "toolaah:dest_jid_version",
        );
        assert_eq!(
            scalar(&mut app, "select count(*) from dest_jid where jid = 'X'").await,
            1
        );
        assert_eq!(
            scalar(
                &mut app,
                "select count(distinct class) from dest_jid where jid = 'X'"
            )
            .await,
            1
        );
        assert_eq!(
            scalar(
                &mut app,
                "select count(*) from dest_jid where jid = 'X' and class = 'lks_group'"
            )
            .await,
            1
        );
        assert_eq!(
            scalar(
                &mut app,
                "select count(*) from dest_jid where jid = 'Y' and class = 'dipen_admin'"
            )
            .await,
            1
        );
    })
    .await;
}

// ---- races --------------------------------------------------------------------------------

/// The two txns' `[after barrier, before COMMIT/ROLLBACK]` intervals intersect.
fn overlapped(a: &Ctx, b: &Ctx) -> bool {
    a.t0 > 0 && b.t0 > 0 && a.t0 <= b.t1 && b.t0 <= a.t1
}

#[derive(Default)]
struct Tally {
    overlapped: usize,
    /// Rounds with at least one broken check.
    violations: usize,
    last_violated: Option<usize>,
    printed: usize,
    winners: [usize; 2],
    replay: usize,
    rollback: usize,
}

impl Tally {
    /// Counts round `round` as violated once; the first few findings are printed in full.
    fn violation(&mut self, suite: &str, round: usize, what: String) {
        if self.last_violated != Some(round) {
            self.violations += 1;
            self.last_violated = Some(round);
        }
        self.printed += 1;
        if self.printed <= 5 {
            eprintln!("invoice_g7_races {suite} round {round} violation: {what}");
        } else if self.printed == 6 {
            eprintln!("invoice_g7_races {suite}: further violations are counted, not printed");
        }
    }
}

#[derive(Clone, Copy)]
enum LiveKey {
    Booking,
    Do,
}

async fn first_current_x100(suite: &'static str, key: LiveKey) {
    run(suite, move |db| async move {
        let mut su = db.su().await;
        let trade = flow::seed_trade(&mut su).await;
        let (mut ca, mut cb) = (db.app().await, db.app().await);
        let mut t = Tally::default();
        for r in 0..ROUNDS {
            // A fresh live key per round: party + booking (the one trade), or party + DO.
            let party = 1000 + i64::try_from(r).unwrap();
            let (booking, do_id) = match key {
                LiveKey::Booking => (Some(trade), None),
                LiveKey::Do => (None, Some(5000 + party)),
            };
            let a = received(
                &mut su,
                &format!("{suite}-{r}-A"),
                Some(party),
                booking,
                do_id,
            )
            .await;
            let b = received(
                &mut su,
                &format!("{suite}-{r}-B"),
                Some(party),
                booking,
                do_id,
            )
            .await;
            let barrier = Arc::new(Barrier::new(2));
            let ta = tokio::spawn({
                let barrier = barrier.clone();
                async move {
                    let mut ctx = Ctx::race(barrier);
                    let out = flow::first_current(&mut ca, &mut ctx, a, 1).await;
                    (ca, ctx, out)
                }
            });
            let tb = tokio::spawn(async move {
                let mut ctx = Ctx::race(barrier);
                let out = flow::first_current(&mut cb, &mut ctx, b, 1).await;
                (cb, ctx, out)
            });
            let (c, xa, oa) = ta.await.unwrap();
            ca = c;
            let (c, xb, ob) = tb.await.unwrap();
            cb = c;
            if overlapped(&xa, &xb) {
                t.overlapped += 1;
            }
            match (&oa, &ob) {
                (Ok(FirstCurrent::Won), Ok(FirstCurrent::Unique)) => t.winners[0] += 1,
                (Ok(FirstCurrent::Unique), Ok(FirstCurrent::Won)) => t.winners[1] += 1,
                _ => t.violation(suite, r, format!("outcomes {oa:?} / {ob:?}")),
            }
            let on_key = match key {
                LiveKey::Booking => format!("party_id = {party} and booking_id = {trade}"),
                LiveKey::Do => format!("party_id = {party} and do_id = {}", 5000 + party),
            };
            let current = scalar(
                &mut su,
                &format!("select count(*) from invoice where {on_key} and status = 'CURRENT'"),
            )
            .await;
            let roots = scalar(
                &mut su,
                &format!("select count(*) from invoice where {on_key} and chain_root_id = id"),
            )
            .await;
            let still_received = scalar(
                &mut su,
                &format!("select count(*) from invoice where {on_key} and status = 'RECEIVED'"),
            )
            .await;
            if (current, roots, still_received) != (1, 1, 1) {
                t.violation(
                    suite,
                    r,
                    format!("CURRENT={current} roots={roots} RECEIVED={still_received}"),
                );
            }
        }
        println!(
            "invoice_g7_races {suite} rounds={ROUNDS} overlapped={} violations={} winners={}/{}",
            t.overlapped, t.violations, t.winners[0], t.winners[1]
        );
        assert_eq!(t.violations, 0, "{suite}: violations");
        assert_eq!(t.overlapped, ROUNDS, "{suite}: every round must overlap");
    })
    .await;
}

/// Table §4 row 2 on `uq_inv_live_booking`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn first_current_x100_party_booking() {
    first_current_x100("first_current_booking", LiveKey::Booking).await;
}

/// Table §4 row 2 on `uq_inv_live_do`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn first_current_x100_party_do() {
    first_current_x100("first_current_do", LiveKey::Do).await;
}

/// Table §4 row 3: two confirms of the same pair.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn confirm_x100() {
    let suite = "confirm";
    run(suite, move |db| async move {
        let mut su = db.su().await;
        let trade = flow::seed_trade(&mut su).await;
        let (mut ca, mut cb) = (db.app().await, db.app().await);
        let mut t = Tally::default();
        for r in 0..ROUNDS {
            let party = 2000 + i64::try_from(r).unwrap();
            let (pair, _) = flow::seed_pair(&mut su, &format!("CF-{r}"), party, trade, false).await;
            let barrier = Arc::new(Barrier::new(2));
            let ta = tokio::spawn({
                let (barrier, pair) = (barrier.clone(), pair.clone());
                async move {
                    let mut ctx = Ctx::race(barrier);
                    let out = flow::confirm(&mut ca, &mut ctx, &pair).await;
                    (ca, ctx, out)
                }
            });
            let tb = tokio::spawn({
                let pair = pair.clone();
                async move {
                    let mut ctx = Ctx::race(barrier);
                    let out = flow::confirm(&mut cb, &mut ctx, &pair).await;
                    (cb, ctx, out)
                }
            });
            let (c, xa, oa) = ta.await.unwrap();
            ca = c;
            let (c, xb, ob) = tb.await.unwrap();
            cb = c;
            if overlapped(&xa, &xb) {
                t.overlapped += 1;
            }
            for o in [&oa, &ob] {
                match o {
                    Ok(Confirm::Replay { .. }) => t.replay += 1,
                    Ok(Confirm::RolledBack(_)) => t.rollback += 1,
                    _ => {}
                }
            }
            match (&oa, &ob) {
                (Ok(Confirm::Confirmed { adjust_id }), Ok(other))
                | (Ok(other), Ok(Confirm::Confirmed { adjust_id }))
                    if !matches!(other, Confirm::Confirmed { .. }) =>
                {
                    if matches!(oa, Ok(Confirm::Confirmed { .. })) {
                        t.winners[0] += 1;
                    } else {
                        t.winners[1] += 1;
                    }
                    if let Confirm::Replay { adjust_id: seen } = other
                        && *seen != Some(*adjust_id)
                    {
                        t.violation(suite, r, format!("replay adjust {seen:?} != {adjust_id}"));
                    }
                }
                _ => t.violation(suite, r, format!("outcomes {oa:?} / {ob:?}")),
            }
            check_confirm_round(&mut su, &pair, suite, r, &mut t).await;
        }
        println!(
            "invoice_g7_races {suite} rounds={ROUNDS} overlapped={} violations={} winners={}/{} \
             replay={} rollback={}",
            t.overlapped, t.violations, t.winners[0], t.winners[1], t.replay, t.rollback
        );
        assert_eq!(t.violations, 0, "{suite}: violations");
        assert_eq!(t.overlapped, ROUNDS, "{suite}: every round must overlap");
    })
    .await;
}

/// The chain (rooted at the old row) has one CURRENT row, the new one; the old row is SUPERSEDED;
/// one `invoice_adjust` row for the pair.
async fn check_confirm_round(
    su: &mut PgConnection,
    p: &Pair,
    suite: &str,
    r: usize,
    t: &mut Tally,
) {
    let (old, new) = (p.old, p.new);
    let current = scalar(
        su,
        &format!("select count(*) from invoice where chain_root_id = {old} and status = 'CURRENT'"),
    )
    .await;
    let new_current = scalar(
        su,
        &format!(
            "select count(*) from invoice where id = {new} and status = 'CURRENT' \
             and chain_root_id = {old} and supersedes_id = {old}"
        ),
    )
    .await;
    let old_superseded = scalar(
        su,
        &format!(
            "select count(*) from invoice where id = {old} and status = 'SUPERSEDED' \
             and superseded_by_id = {new}"
        ),
    )
    .await;
    let adjusts = scalar(
        su,
        &format!(
            "select count(*) from invoice_adjust where old_invoice_id = {old} \
             and new_invoice_id = {new}"
        ),
    )
    .await;
    if (current, new_current, old_superseded, adjusts) != (1, 1, 1, 1) {
        t.violation(
            suite,
            r,
            format!(
                "chain CURRENT={current} new CURRENT={new_current} old SUPERSEDED={old_superseded} \
                 adjust rows={adjusts}"
            ),
        );
    }
}

// ---- lock order ---------------------------------------------------------------------------

/// `contracts/sql/lock_order.txt`, one table per line (same reader as `net_invoice_link`).
fn lock_order() -> Vec<String> {
    let root = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let text = std::fs::read_to_string(root.join("../../contracts/sql/lock_order.txt")).unwrap();
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The `toolaah_db::check_lock_order` rule against `lock_order.txt`: ranks never decrease, ids
/// strictly increase within a table, an unknown table fails.
fn check_lock_order(seq: &[(String, i64)]) -> Result<(), String> {
    let order = lock_order();
    let mut prev: Option<(usize, &str, i64)> = None;
    for (table, id) in seq {
        let Some(rank) = order.iter().position(|t| t == table) else {
            return Err(format!("lock order: unknown table ({table}, {id})"));
        };
        if let Some((prev_rank, prev_table, prev_id)) = prev
            && (rank < prev_rank || (rank == prev_rank && *id <= prev_id))
        {
            return Err(format!(
                "lock order: ({table}, {id}) after ({prev_table}, {prev_id})"
            ));
        }
        prev = Some((rank, table, *id));
    }
    Ok(())
}

/// The rule itself rejects what `lock_order.rs` rejects.
fn check_lock_order_rejects() {
    let s = |v: &[(&str, i64)]| -> Vec<(String, i64)> {
        v.iter().map(|(t, i)| ((*t).to_owned(), *i)).collect()
    };
    assert!(check_lock_order(&s(&[("invoice", 1), ("trade", 2)])).is_err());
    assert!(check_lock_order(&s(&[("invoice", 2), ("invoice", 2)])).is_err());
    assert!(check_lock_order(&s(&[("invoice", 3), ("invoice", 2)])).is_err());
    assert!(check_lock_order(&s(&[("nope", 1)])).is_err());
}

/// Writes the probe's snapshots and the derived sequence to `$CR198_PG_LOCKS_OUT` (appended), or
/// stdout.
fn write_locks(probe: &LockProbe) {
    let mut text = probe.text.clone();
    text.push_str("derived (table, id):");
    for (t, id) in &probe.seq {
        text.push_str(&format!(" ({t}, {id})"));
    }
    text.push_str("\n\n");
    match std::env::var("CR198_PG_LOCKS_OUT") {
        Ok(path) if !path.is_empty() => {
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .unwrap_or_else(|e| panic!("CR198_PG_LOCKS_OUT {path}: {e}"));
            f.write_all(text.as_bytes()).unwrap();
        }
        _ => print!("{text}"),
    }
}

fn tables(seq: &[(String, i64)]) -> Vec<&str> {
    seq.iter().map(|(t, _)| t.as_str()).collect()
}

/// Table §4 row 7: confirm/supersede, `CONFIRM_UI_PLAN` `sheet_not_posted`, with one ISSUED DN so
/// the note steps lock a row. The seed puts `old.id > new.id`.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn lock_order_confirm_supersede() {
    run("lockcf", |db| async move {
        let mut su = db.su().await;
        seed_issuer(&mut su).await;
        let trade = flow::seed_trade(&mut su).await;
        let settlement = flow::seed_settlement(&mut su, trade).await;
        let (pair, dn) = flow::seed_pair(&mut su, "LO", 7, trade, true).await;
        assert!(pair.old > pair.new, "seed must put old.id > new.id");
        let mut app = db.app().await;
        let probe = LockProbe::new(db.su().await, &mut app, "lock_order_confirm_supersede").await;
        let mut ctx = Ctx::probe(probe);
        let out = flow::confirm(&mut app, &mut ctx, &pair).await;
        let probe = ctx.probe.take().unwrap();
        write_locks(&probe);
        assert!(matches!(out, Ok(Confirm::Confirmed { .. })), "{out:?}");
        // The plan path; DO_CURRENT_REV runs only when the old row has a DO (plan.rs header).
        let path: Vec<&str> = CONFIRM_UI_PLAN
            .path("sheet_not_posted")
            .unwrap()
            .into_iter()
            .filter(|s| *s != sql::DO_CURRENT_REV)
            .collect();
        assert_eq!(ctx.ran, path, "statements run vs CONFIRM_UI_PLAN");
        let invoice: Vec<i64> = probe
            .seq
            .iter()
            .filter(|(t, _)| t == "invoice")
            .map(|(_, id)| *id)
            .collect();
        assert_eq!(
            invoice,
            vec![pair.new, pair.old],
            "pair locked in ascending id order"
        );
        let note: Vec<i64> = probe
            .seq
            .iter()
            .filter(|(t, _)| t == "note")
            .map(|(_, id)| *id)
            .collect();
        assert_eq!(
            note,
            dn.into_iter().collect::<Vec<_>>(),
            "the DN by its stored ref"
        );
        assert!(probe.seq.contains(&("settlement".to_owned(), settlement)));
        assert_eq!(check_lock_order(&probe.seq), Ok(()), "{:?}", probe.seq);
        let ts = tables(&probe.seq);
        let at = |t: &str| ts.iter().position(|x| *x == t).unwrap_or(usize::MAX);
        assert!(
            at("invoice") < at("note")
                && at("note") < at("invoice_adjust")
                && at("invoice_adjust") < at("outbox")
                && at("outbox") < at("ledger_head")
                && at("ledger_head") < usize::MAX,
            "{ts:?}"
        );
        check_lock_order_rejects();
    })
    .await;
}

/// Table §4 row 7: first-CURRENT, `FIRST_CURRENT_PLAN` `savepoint_success`.
#[tokio::test]
#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]
async fn lock_order_first_current() {
    run("lockfc", |db| async move {
        let mut su = db.su().await;
        let trade = flow::seed_trade(&mut su).await;
        let id = received(&mut su, "LF-1", Some(7), Some(trade), None).await;
        let mut app = db.app().await;
        let probe = LockProbe::new(db.su().await, &mut app, "lock_order_first_current").await;
        let mut ctx = Ctx::probe(probe);
        let out = flow::first_current(&mut app, &mut ctx, id, 1).await;
        let probe = ctx.probe.take().unwrap();
        write_locks(&probe);
        assert_eq!(out, Ok(FirstCurrent::Won));
        let path = FIRST_CURRENT_PLAN.path("savepoint_success").unwrap();
        assert_eq!(ctx.ran, path, "statements run vs FIRST_CURRENT_PLAN");
        assert_eq!(check_lock_order(&probe.seq), Ok(()), "{:?}", probe.seq);
        assert_eq!(
            probe.seq,
            vec![
                ("trade".to_owned(), trade),
                ("invoice".to_owned(), id),
                ("ledger_head".to_owned(), 1)
            ]
        );
        check_lock_order_rejects();
    })
    .await;
}

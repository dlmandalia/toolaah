# CR-090 defects

## D1: G-61-12 cannot go green with the guard alone; its identity assert conflicts with 0216 (closed, ADR-032)

**Status:** closed in round 2 by ADR-032. Round 1 stopped here (spec requirement 9: no relaxing, no
fixture or view edit) and escalated.

**Ruling (ADR-032).** Lakshmana, 07-12 22:30 IST, technical (Friday 23:47 rule: the LLD is the spec of
record), relayed by @dlmandalia in feedback-1. LLD api §7 is the spec of record ("members read
`pending = 0` everywhere (view term)"); this is option 2 below. Migration 0216's pending term does not
change and the assert does not move to e2e. The over-stamp guard stays as written. G-61-12's identity
assert for an unstamped net member follows §7 / 0216: `pending = greatest(qty - delivered_qty -
short_closed_qty - resid_e4, 0)`, with `resid_e4` the largest over the trade's nets as in the view. A
stamped trade, or a trade in no net, keeps `delivered_qty + pending + short_closed_qty = qty`. No other
assertion is skipped, pinned, ignored or weakened. `read.rs` (a16, g61_5) belongs to #681 under the same
ADR and is not touched here.

**Fix (round 2).** `crates/toolaah-read/tests/delivery_net_g7/credit.rs` `identity_breaks` checks the §7
formula for unstamped members and the FR-17 identity otherwise. With the guard, G-61-12 passes: the
stamp 2000 commits and its identity holds, the over-stamp 3000 is rejected (P0001
`toolaah:short_over_stamp`), T2 stays unstamped and reads pending 0 under §7 (`linux.log`, AC2). Without
the guard it still fails with `left: (1, 1)`: the over-stamp commits, and the stamped T2 breaks the FR-17
identity, 48000 + 0 + 3000 <> 50000 (`red.log`). The guard file moved from 0224 to 0225 because CR-091
took 0224 on main (spec requirement 1, next free number).

**Round 1: what happened with 0224 applied and the old assert.** `cargo test -p toolaah-read
--features postgres --locked --test delivery_net_g7 -- --ignored g61_12_over_stamp_breaks_identity`
(round 1 `linux.log` at commit 29651cb8, section AC2):

- the positive control (stamp 2000 on party A's T2) commits and its identity holds;
- the over-stamp 3000 on party B's T2 is now rejected: `Err(Database(PgDatabaseError { code: "P0001",
  message: "toolaah:short_over_stamp", detail: Some("trade 4 qty 50000 delivered 48000
  short_closed_qty 3000") ... }))`;
- T2 stays unstamped (`stamped = 0`);
- but `identity_breaks` still returns 1, so the assert `(breaks, stamped) == (0, 0)` fails with
  `left: (1, 0)`. On the base it was `left: (1, 1)` (`red.log`).

**Root cause.** `identity_breaks` checks `delivered_qty + pending + short_closed_qty = qty` in
`trade_delivery_v`. Since `contracts/sql/0216_trade_delivery_v_net.sql` the view's pending for a net
member is

    greatest(qty - delivered - short_closed_qty - max(resid_e4), 0)

by design ("members read pending 0 and their short shows only through delivery_net_alloc_v"). For
party B's unstamped T2: qty 50000, delivered 48000 (47000 + the 1000 credit receipt), short_closed 0,
resid_e4 3000, so pending = greatest(50000 - 48000 - 0 - 3000, 0) = 0 and the sum is 48000, not
50000. The credit (delivery_net_credit) is not subtracted from resid in the view.

So for any unstamped net member with resid_e4 > 0 the view breaks the identity, whatever the trigger
does. No guard on `trade` can make the second half of G-61-12 pass: the rejected stamp has to leave
the trade unstamped (asserted), and an unstamped member always reads pending 0. The positive control
only holds because the stamp 2000 fills exactly the gap that 0216 removes from pending.

**The round 1 options (ADR-032 ruled option 2):**
1. Change the 0216 member pending term (for example to subtract `resid_e4 - credits` rather than
   `resid_e4`, or to leave pending in place until the net settles). Needs an LLD ruling: it changes
   the FR-157 report and G-61-5 ("members pending 0"); `trade_delivery_v` changes are out of scope.
2. Narrow G-61-12's identity assert to the stamp itself (for example assert only `stamped = 0` and
   the P0001 error) for unstamped members. That weakens the test, which the issue forbids without a
   recorded decision.
3. The issue's fallback: the identity becomes an application invariant and the raw part of G-61-12
   moves to e2e. Needs a recorded decision.

**What the branch delivers.** 0225 rejects every stamp with `delivered + short_closed_qty > qty`
(P0001, `toolaah:short_over_stamp`), and G-61-12 passes under ADR-032 (`linux.log`). The guard did not
trip any other `postgres` test (D2).

## D2: three AC6 failures that are not caused by 0224 (pre-existing on main; gone in round 2)

**Status:** round 2 (`linux.log`, origin/main 4ed1bf29 merged, CR-089 #681 included): all three pass
with 0225 applied, and every AC6 suite is green with no SKIP. Round 1 notes follow.

AC6 (`cargo test -p <crate> --features postgres --locked --no-fail-fast -- --include-ignored` with
`TOOLAAH_TEST_PG_URL` and `TOOLAAH_TEST_DB_URL` on the fresh cluster) is green for toolaah-trade,
toolaah-alloc and toolaah-stock. Apart from G-61-12 (D1) it has three failures, and each one fails the
same way with 0224 moved aside (base check at the end of `linux.log`):

- `toolaah-delivery` `delivery_net::pg::cr063::cr063_note_proof_as_toolaah_app` panics with "toolaah_app
  must not read note". The suite applies every contracts/sql file, so 0220 (CR-081) grants toolaah_app
  SELECT on note. CR-081 vs the CR-063 proof; 0224 has no grant and the privilege dumps are identical.
- `toolaah-read` `delivery_net_g7::read::a16_shared_trade_shows_once` and
  `g61_5_members_pending_zero_and_fulfilled_gone`: the CR-089 read regressions (#681), out of scope here.

Note: without `TOOLAAH_TEST_DB_URL` the per-schema pg suites of toolaah-trade, -delivery, -alloc and
-stock print `SKIP` and pass, so the AC6 command as written in the spec proves nothing unless both
variables are set. `run.sh` requires both.

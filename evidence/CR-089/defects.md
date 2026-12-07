# CR-089 defects: pending-delivery report vs G7 tests (a16, g61_5); core-bin report route 500

Base: origin/main 942db5ec (round 1), ab02d80a (round 2). Issue #681. Round 1 outcome:
**conflict**, evidence only. Round 2: **ADR-032 closed the conflict** (Lakshmana ruling 07-12 22:30
IST: LLD api §7 is the spec of record). `REPORT_SQL` stays as it is; the G7 tests a16 and g61_5 now
expect the §7 tuples below (C-1, C-2). No product code or migration changes.

Server for every run: docker `postgres:16` (16.16), trust auth, `fsync=off`, a fresh container
`cr089-pg` on 127.0.0.1:55389 started for this job (`TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:55389/postgres`).

## Bisect (`bisect.log`, `bisect.sh`)

| Commit | What | a16 | g61_5 |
|---|---|---|---|
| 87c98692 | U3.32 merge commit (the G7 tests as written) | ok | ok |
| bd072774 | parent of the first CR-062 commit (merge train with U3.32) | ok | ok |
| c385c3de | CR-062 commit 1: tests only (`tests/pending_delivery`, `tests/pg`), no `src/` or `contracts/sql` change | ok | ok |
| **5ef9f91c** | CR-062 commit 2: "report netted term and live-net alloc shares, decode and JSON", PR #640 (merge 314ed1bb) | **FAILED** `read.rs:218` (200000, 160000, 3000) vs (100000, 60000, 10000) | **FAILED** `read.rs:135` (120000, 107000, 12000) vs (20000, 10000, 10000) |

First failing commit: **5ef9f91c, PR #640 (CR-062)**. It is the only commit in 87c98692..main that
changes `crates/toolaah-read/src/pending_delivery/report.sql` (blob 2db234cc at the three green
points, bc6024f4 at 5ef9f91c and on main). Between 87c98692 and 5ef9f91c no `contracts/sql` file
changes; after it only 0220, 0221 and 0222 are added, and none touches `trade`, `trade_delivery_v`,
`delivery_net*` or `delivery_net_alloc_v` (the only later read-crate `src/` change is a doc rewrap in
`pending_delivery/mod.rs`). Explanation: CR-062 implemented LLD api §7 in
`REPORT_SQL`. It keeps every member of a live net (`AWAIT_PICK`, `CARRIED`,
`PRICE_DIFF_AWAIT_FIX`) in the report through `l.trade_id is not null`, even when its view pending is
0, and reports such a member's pending as its `delivery_net_alloc_v` share (`a.alloc_e4`) instead of
its `trade_delivery_v` pending. The G7 read tests a16 and g61_5 were written (U3.32) against the
statement before CR-062 (`read.rs` module doc: "The net term … is not in the report yet (CR-062
open)"), where the report keeps only `d.pending > 0` trades at their view pending. So the extra
booked / delivered (fully delivered and carried members now in the report) and the different
pending (alloc shares) are the CR-062 rule, not a double count of one trade: each trade still has
exactly one row.

## Why no fix (spec requirement 2)

§7 (`04-lld/12-delta-v061-api.md` lines 28-29, main checkout, untracked):

> L28: "Members read `pending = 0` everywhere (view term). Shorts appear only via
> `delivery_net_alloc_v` rows, `alloc_e4 > 0`, on that trade's `promised_date` / 'No date'."
>
> L29: "`booked = Σ qty` · `delivered = Σ LEAST(delivered_qty, qty)` · `netted = Σ_{live-net members}
> GREATEST(qty − delivered_qty, 0) − Σ alloc_e4` (shown only if > 0) · `pending = Σ_{non-members}
> pending + Σ alloc_e4`. Identity **`booked − delivered − netted = pending`** exact in bigint.
> Formula wins. … Live-net membership = `EXISTS delivery_net_trade JOIN delivery_net ix_dn_live`."

`ix_dn_live` (`contracts/sql/0214_delivery_net.sql:67`) is `status IN ('AWAIT_PICK', 'CARRIED',
'PRICE_DIFF_AWAIT_FIX')`; `delivery_net_alloc_v` (0217) uses the same statuses.

### C-1: a16 contradicts §7 and `tests/pg/net.rs`

Fixture (`read.rs:187-223`): T sell qty 10 kg, 6 kg delivered (DO 1 and DO 2). Net 1 (DO 1,
`net_e4 = -1000`, AWAIT_PICK): T (`w_e4` 100000, resid 3 kg) and U1 (qty 5 kg, 5 kg delivered,
`w_e4` 50000). Net 2 (DO 2, `net_e4 = -2000`, AWAIT_PICK): T (`w_e4` 100000, resid 2 kg) and U2
(as U1). All three trades are promised 2026-12-10, so there is one date row either way.

`delivery_net_alloc_v` (0217: `floor(P * w / W)`, remainder +1 by `r DESC, trade_id`):
- net 1, P = 1000, W = 150000: T floor 666 r 100000, U1 floor 333 r 50000, rem 1 to T: **T 667, U1 333**;
- net 2, P = 2000, W = 150000: T floor 1333 r 50000, U2 floor 666 r 100000, rem 1 to U2: **T 1333, U2 667**.

All three trades are live-net members with `alloc_e4 > 0`, so §7 L28 puts all three in the report
and L29 gives:

| | booked | delivered | netted | pending |
|---|---|---|---|---|
| T | 100000 | 60000 | GREATEST(100000 − 60000, 0) − (667 + 1333) = 38000 | 0 + 2000 = 2000 |
| U1 | 50000 | 50000 | 0 − 333 = −333 | 333 |
| U2 | 50000 | 50000 | 0 − 667 = −667 | 667 |
| **date row** | **200000** | **160000** | **37000** | **3000** |

Identity 200000 − 160000 − 37000 = 3000. This is exactly what main returns.

| Assertion | Expects | §7 gives | Contradiction |
|---|---|---|---|
| `crates/toolaah-read/tests/delivery_net_g7/read.rs:218` | (booked, delivered, pending) = (100000, 60000, 10000) | (200000, 160000, 3000) | U1 and U2 have `alloc_e4 > 0` in live nets, so L28 shows them (+50000 booked, +50000 delivered each); T is a live-net member, so L28/L29 give it pending = its alloc sum 2000, never its view pending 10000 (1 kg). |
| `read.rs:220` | grand sell booked = 100000 ("T booked once") | 200000 | Same: U1 and U2 are in. T itself is booked once (one row per trade); the extra 100000 is U1 + U2, not a second T. |
| `read.rs:217` | one date row | one date row | No contradiction (all three on 2026-12-10). |

LLD line the test relies on: G7b A16 (a) (`04-lld/12-delta-v061-g7b.md:23`): "seeded (owner role)
two live nets sharing T, D3 +0.2: total credit 0.2, not 0.4; FR-157 shows T once". The statement on
main already shows T once; the test's `(…, KG)` pending and grand booked 10 kg additionally assume
the pre-CR-062 rule (members with view pending 0 left out, view pending reported).

The same tuple also contradicts `crates/toolaah-read/tests/pg/net.rs` (CR-062, real PG), which pins
the §7 rule on equivalent members:
- `net.rs:122-133` (leaf of `pg_net_golden_working_line_and_alloc_rows`, asserted at `net.rs:163`
  and `net.rs:186`): T1, an over-delivered live member with view pending 0 and alloc 1000, is shown
  with booked 50000, delivered 50000, pending 1000. U1/U2 in a16 are the same kind of member
  (delivered ≥ qty, alloc > 0); leaving them out to pass `read.rs:218/220` drops this row.
- `net.rs:134-145` and `net.rs:186`: T2, a short live member, reports pending = its alloc 1000, not
  its view pending 0. a16 needs T's view pending (10000) instead of its alloc (2000).
- `net.rs:273-276` (`pg_net_non_members_unchanged`): the live member of party C reports pending =
  alloc 2000, netted 0.

A per-member `GREATEST(view pending, alloc)` would give T 10000 and keep the golden numbers, but it
is not §7 L29 (`pending = Σ_{non-members} pending + Σ alloc_e4`), it still does not remove U1/U2,
and the only property separating U1/U2 (delivered = qty) from golden T1 (delivered > qty) is not a
rule in any LLD line. Not built.

### C-2: g61_5 contradicts §7

Fixture (`read.rs:65-147`, `pair` at `read.rs:16-48`): party A, silver, five 2-member nets of
5 kg trades with `w_e4` 50000 each, plus one non-member N (qty 2 kg, 1 kg delivered, DO 106). The
nets end in NET_ZERO (`z`), AWAIT_FIX (`ef`), CARRIED (`cf`), SETTLED (`st`) and FULFILLED (`fu`,
after the 0.3 kg fill and the 0.2 kg credit). Only `cf` is live (`CARRIED` is in `ix_dn_live`).
`cf` = `pair(…, 103, 1000, -3000)`: T1 qty 50000, 51000 delivered, resid 0; T2 qty 50000, 47000
delivered, resid 3000; `net_e4 = 1000 − 3000 = −2000`, P = 2000, W = 100000: **alloc 1000 each**.
Members of `z`, `ef`, `st`, `fu` are not live members, so they are non-members at view pending 0
(asserted at `read.rs:98-102` and `read.rs:119-123`) and drop out.

| | booked | delivered | netted | pending |
|---|---|---|---|---|
| N (non-member) | 20000 | 10000 | 0 | 10000 |
| cf T1 | 50000 | LEAST(51000, 50000) = 50000 | GREATEST(50000 − 51000, 0) − 1000 = −1000 | 1000 |
| cf T2 | 50000 | 47000 | 3000 − 1000 = 2000 | 1000 |
| **date row** | **120000** | **107000** | **1000** | **12000** |

Identity 120000 − 107000 − 1000 = 12000. This is exactly what main returns.

| Assertion | Expects | §7 gives | Contradiction |
|---|---|---|---|
| `read.rs:130-134` | one date row | one date row | No contradiction (all on 2026-12-10). |
| `read.rs:135-138` | (booked, delivered, pending) = (20000, 10000, 10000) | (120000, 107000, 12000) | `cf` is CARRIED, a live status (L29 "ix_dn_live"); its members have `alloc_e4 > 0`, so L28 shows them. |
| `read.rs:140-144` | grand sell (booked, pending) = (20000, 10000), "nothing counted twice" | (120000, 12000) | Same. Nothing is counted twice: each of N, cf T1, cf T2 is one row. |

LLD line the test relies on: G7 G-61-5 (`04-lld/12-delta-v061-g7.md:9`): "net 0, net>0, carry,
settle leave `trade_delivery_v` pending 0 for members; later delivery fills a carried net → FU, row
gone, no double count". That line is about `trade_delivery_v` (asserted at `read.rs:98-102` and
`read.rs:119-123`, which pass) and the FU net's alloc row (`read.rs:110-118`, passes). The FR-157
assertions at `read.rs:135` and `read.rs:140` read "members not in the report" into it, which §7
L28 does not allow for a carried (live) net with an open short.

The only statement that passes g61_5 must leave out `CARRIED` members (or all live members with
view pending 0). Leaving out CARRIED contradicts §7 L29's live set and 0217; leaving out all
view-pending-0 members fails `net.rs:163` / `net.rs:186` (golden T1 and T2, AWAIT_PICK) and
`net.rs:273-276`. No statement or new migration meets §7, `tests/pg/net.rs` and both G7 tests, so
no 0224 and no `REPORT_SQL` change.

### Stale doc comments (round 1; the `read.rs` ones were rewritten in round 2)

- `crates/toolaah-read/tests/delivery_net_g7/read.rs:3-5` (module doc): "The net term
  (`pending_net::NET_TERM_SQL`) is not in the report yet (CR-062 open)". CR-062 merged (PR #640).
- `read.rs:182-184` (a16 doc): "`PgReportStore` (`REPORT_SQL`, unchanged) shows T in exactly one date
  row with booked 10, not 20". `REPORT_SQL` changed in 5ef9f91c.
- `crates/toolaah-read/tests/delivery_net_g7/README.md:98` ("`REPORT_SQL` unchanged") and
  `README.md:127-128` ("not wired into `REPORT_SQL` until CR-062"): the same.

## ADR-032 (round 2)

ADR-032 picks §7 / CR-062 (option A of the round 1 decision). Changed in
`crates/toolaah-read/tests/delivery_net_g7/read.rs`, expected numbers only, every assertion kept:
- a16 (`read.rs:221`): (booked, delivered, pending) (100000, 60000, 10000) -> (200000, 160000,
  3000), the C-1 date row; `read.rs:223` grand booked 100000 -> 200000 (T, U1, U2 once each).
- g61_5 (`read.rs:137`): (20000, 10000, 10000) -> (120000, 107000, 12000), the C-2 date row;
  `read.rs:142` grand (booked, pending) (20000, 10000) -> (120000, 12000).
- The module doc and the a16 / g61_5 doc comments now describe the §7 rule.

The `read.rs` line numbers in C-1, C-2 and the bisect table are as of round 1 (942db5ec).

Not changed: `credit.rs` (g61_12 is #682 under the same ADR), `tests/pg/net.rs`, `README.md` of the
G7 suite (only `read.rs` is in this round's scope; see Still open), `REPORT_SQL`, any migration.
With these, the AC 2 suite reports 28 passed and 1 failed (g61_12) on a fresh cluster.

## Failure 3: core-bin route 500 (`route_repro.sh`, `route_repro.log`)

Round 2: PR #672 (U2.00q, commit 492a6b26, merge 034f3204; the feedback named #617) replaced the
route test's `const SQL` list with every `contracts/sql` migration in name order. On ab02d80a
plus this branch `pending_delivery_route_real_pg_report` and `pending_delivery_route_real_pg_2026`
pass (`linux.log`, `windows.log`), so no route test change is needed. `route_repro.sh` now reads the
list from `ROUTE_REF` (default 942db5ec, the last base that had it) and still reproduces the round 1
error below.

`route_repro.sh` builds a throwaway database from exactly the 14 files of the route test's
`const SQL` list (read from the test file at `ROUTE_REF`), as `toolaah_app` (the route test applies and reads as
the app role), inserts the route test's seed and runs `report.sql` with `$1` null in a READ ONLY
REPEATABLE READ transaction. Result:

```
ERROR:  42P01: relation "delivery_net_trade" does not exist
LINE 34:     from delivery_net_trade m
SQLSTATE 42P01
MESSAGE relation "delivery_net_trade" does not exist
```

(LINE 34 of the prepared text is `report.sql:33`; line 1 is the `prepare` line.)
`crates/toolaah-read/src/pg/error.rs:15` maps every non-57014 sqlx error to `INTERNAL` "database
error", which the route renders as 9001 "the report could not be read"; by design the DB text is
never carried (`pg_map_never_leaks_the_db_message`). Neither error file is changed.

Cause, in core-bin: `crates/toolaah-core-bin/tests/pending_delivery_route.rs:105-120` (`const SQL`)
ends at `0210_carry_settle_ask.sql`. Since 5ef9f91c `REPORT_SQL` also reads `delivery_net` and
`delivery_net_trade` (`contracts/sql/0214_delivery_net.sql`) and `delivery_net_alloc_v`
(`contracts/sql/0217_delivery_net_alloc_v.sql`), and expects `trade_delivery_v` as redefined by
`contracts/sql/0216_trade_delivery_v_net.sql` (the list has the 0209 view). Missing from the list:
**`0214_delivery_net.sql`, `0216_trade_delivery_v_net.sql`, `0217_delivery_net_alloc_v.sql`**. A
probe (ad hoc, same server, as `toolaah_app`: the 14 files plus those three, then `prepare` /
`execute` of `report.sql` with `$1` null) applied cleanly and ran the statement without error. The
whole gap after 0210 is 0211-0222; which of them the list takes is PR #672's call.

## Closed

| # | Was | Now | Pinned by |
|---|---|---|---|
| B-1 | Issue #681: which commit broke a16 and g61_5 | 5ef9f91c (PR #640, CR-062); green at 87c98692, bd072774 and c385c3de | `bisect.log` |
| R-1 | Issue #681 test 3: route 500 with no DB text | `42P01 relation "delivery_net_trade" does not exist` on the route test's 14-file schema; cause in the core-bin test's migration list. PR #672 now applies every migration and the route test passes | `route_repro.log`, `linux.log`, `windows.log` |
| C-1, C-2 | a16 / g61_5 vs LLD api §7: which rule FR-157 follows for live-net members | ADR-032: §7 is the spec of record; `read.rs` a16 and g61_5 expect the §7 tuples, `REPORT_SQL` unchanged | `read.rs:137`, `:142`, `:221`, `:223` |

## Choices to confirm

- Round 1 took the conflict outcome (no code). Round 2 follows ADR-032 and the feedback: only the
  expected tuples of a16 and g61_5 and the stale `read.rs` doc comments changed.
- `route_repro.sh` reads the route list at 942db5ec, since the list is gone on main.
- The bisect ran a fourth point, c385c3de (CR-062 tests only), to show the first failing commit is
  5ef9f91c and not the commit before it.
- `route_repro.sh` applies and reads as `toolaah_app` in a database it owns, as the route test does
  in its own schema; `read.rs:217` / `:130` (one date row) are not part of the conflict.
- `run.sh` does not stop on a failing test: on this outcome a16, g61_5 and g61_12 fail on main by
  design of the evidence.

## Still open

| # | Gap | Owner |
|---|---|---|
| g61_12 | `g61_12_over_stamp_breaks_identity` fails (`credit.rs:340`, U3.32 D2), unchanged here. | #682 (CR-090, ADR-032) |
| docs | `crates/toolaah-read/tests/delivery_net_g7/README.md:98` and `:127-128` still say `REPORT_SQL` is unchanged / the net term is not wired in until CR-062. Outside this round's `read.rs`-only scope. | follow-up docs CR |
| tests | The read crate's pg and G7 suites are not in `factory/checks.sh` (protected); their output is in `linux.log` and `windows.log`. | factory owner |

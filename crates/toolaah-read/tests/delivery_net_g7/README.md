# delivery_net_g7 (U3.32 slice 1, FR-163 G7)

Database-level G7 tests for the v061 delivery net (`04-lld/12-delta-v061-g7.md` G-61-2, -4, -5,
-7, -10, -12, -13, -14; `12-delta-v061-g7b.md` A4, A5, A7, A8, A15, A16, A19, A20; guards §1, §2;
data §1). They run against `contracts/sql/0214_delivery_net.sql`, `0215_net_ask_event_note.sql`,
`0216_trade_delivery_v_net.sql` and `0217_delivery_net_alloc_v.sql` as merged by U2.61, with every
other migration applied too. Every attack and every allowed-direction statement runs on a
connection logged in as `toolaah_app` (asserted: `current_user = session_user = 'toolaah_app'`,
not a superuser). Each rejection is asserted by SQLSTATE plus the trigger rule token
(`toolaah:<rule>`), the constraint or index name, or `42501` for a REVOKE. The end-to-end flows,
the R-9 concurrency bar and the benches are follow-ups (`evidence/U3.32/coverage.md`).

## Server

- PostgreSQL **16**, reachable from the test host.
- `TOOLAAH_TEST_PG_URL`: a `postgres://` URL for a role that may CREATE and DROP DATABASE and
  applies the migrations (a superuser on a throwaway cluster), pointing at an admin database such
  as `postgres`. The tests read nothing else.
- `toolaah_app` must be able to log in from the test host **without a password** (trust auth). The
  role comes from `contracts/sql/0014_grants_roles.sql`; the tests never alter roles, passwords or
  `pg_hba.conf`.
- If the variable is unset or empty, or the server cannot be reached, every test fails with a
  message naming `TOOLAAH_TEST_PG_URL`. Nothing skips.

A throwaway cluster, for example:

```
docker run -d --rm --name pg16 -p 127.0.0.1:7410:5432 -e POSTGRES_HOST_AUTH_METHOD=trust \
  postgres:16 -c fsync=off
```

## Run

The tests are `#[ignore]`d (reason: needs PostgreSQL), so `cargo test --workspace` lists them as
ignored. The crate's PostgreSQL client (sqlx) is behind its `postgres` feature.

Linux (bash):

```
export TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:7410/postgres
cargo test -p toolaah-read --features postgres --test delivery_net_g7 -- delivery_net_g7 --include-ignored --skip g61_2_remainder_full
cargo test -p toolaah-read --features postgres --test delivery_net_g7 -- delivery_net_g7::remainder::g61_2_remainder_full_1e6 --include-ignored --exact --nocapture
```

Windows (pwsh):

```
$env:TOOLAAH_TEST_PG_URL = "postgres://postgres@127.0.0.1:7410/postgres"
cargo test -p toolaah-read --features postgres --test delivery_net_g7 -- delivery_net_g7 --include-ignored --skip g61_2_remainder_full
cargo test -p toolaah-read --features postgres --test delivery_net_g7 -- delivery_net_g7::remainder::g61_2_remainder_full_1e6 --include-ignored --exact --nocapture
```

Every test path carries `delivery_net_g7`, so `-- delivery_net_g7` selects them all, and every
test name starts with its item id. The standard run skips the 10^6-case G-61-2 test; the evidence
runs it on its own (`evidence/U3.32/run.sh`). Without the feature the target compiles one ignored
test that fails when run, naming the feature and the variable.

## What each test does

1. Creates its own database `toolaah_u332_<pid>_<rule>_<n>` on the URL's connection.
2. Applies every `contracts/sql/*.sql` in filename order on that (owner) connection. No file name is
   hard-coded. A file that creates or alters roles (`0014`, `0110`) is applied under
   `pg_advisory_lock(hashtext('toolaah_rsc_apply'))` on the admin database (the U3.28 / U3.30 key),
   so parallel tests and other runs never race on those cluster-wide roles.
3. Seeds fixtures on the owner connection (triggers still fire). A net and its members are seeded in
   one transaction (`trg_dnt_member` requires the net's own xid); every member trade is a sell
   trade with a RELEASED peti allocation stamped with the net's DO (`allocation.do_id`).
4. Runs the attacks and the allowed-direction statements as `toolaah_app`.
5. Drops the database with `DROP DATABASE … WITH (FORCE)` whether the test passed or panicked.

| Test | Statement as `toolaah_app` | Expected |
|---|---|---|
| g61_2_remainder_property | `delivery_net_alloc_v` on 11 real nets (K = 1, 2, 3, 5, 16, 127, 128 and the cap cases), then 10,000 cases through its definition | rows = i128 reference; `SUM = P`; `alloc >= 0`; rerun same |
| g61_2_remainder_full_1e6 | 10^6 cases through the view definition | same; prints the case count and seed |
| g61_2_zero_w_and_negative_p_rejected | W = 0 on the net / a member; live net with `net_e4 > 0`; credit past the short | `23514 delivery_net_w_e4_check` / `delivery_net_trade_w_e4_check`; `P0001 toolaah:net_immut` (trigger before the CHECK) |
| g61_4_child_update_delete_denied | UPDATE, DELETE, TRUNCATE each child; DELETE the net | `42501`; rows unchanged |
| g61_4_member_insert_from_other_xid | member INSERT after the net committed | `P0001 toolaah:net_immut` |
| g61_4_second_net_same_key | second net on DO + party + side + commodity | `23505 delivery_net_do_party_side_commodity_key` |
| g61_4_allowed_move_sp_to_cf | AWAIT_PICK > CARRIED | commits (positive control) |
| g61_4_backward_and_skipped_status | CF > SP, ST > PD, SP > ST, Z > FU | `P0001 toolaah:net_immut`; status unchanged |
| g61_4_second_issued_note_per_net | second ISSUED note of a net | `23505 ux_note_net_issued` (red: defects.md D1) |
| g61_4_second_event_per_net_trade_kind | second FR-162 event per (net, trade, kind) | `23505 ux_event_net` |
| g61_4_second_open_ask_per_net | second OPEN `net_fix` / `carry_settle` ask on a net | `23505 ux_ask_open_net` |
| g61_5_members_pending_zero_and_fulfilled_gone | read: nets Z, EF, CF, ST, then CF > FU after a fill | member pending 0; no alloc row for FU; FR-157 counts the non-member only |
| g61_7_working_line_identity | read: T1 5 / 5.1, T2 5 / 4.7 | delivered 9.7, netted 0.1, pending 0.2, identity exact |
| g61_10_over_credit_and_non_member_credit | credit past the cap; credit of a non-member | `P0001 toolaah:net_immut`; `23503 delivery_net_credit_net_id_trade_id_fkey` |
| g61_10_alloc_view_executes_with_case | SELECT the view; `pg_get_viewdef` | rows; `CASE`, no `::int` |
| g61_12_over_stamp_breaks_identity | stamp `resid - credit` (party A); over-stamp `resid` (party B) | A commits, identity holds; B rejected, identity holds (red: defects.md D2) |
| g61_13_a4_net_sums_at_commit | 0 members, wrong w / petis / d sum, K = 129; K = 128 | COMMIT `P0001 toolaah:net_sums`; K = 128 commits |
| g61_14_two_commodity_nets_one_invoice | two links to one chain root; relink with `ON CONFLICT (net_id) DO NOTHING` | 2 rows, then 0; no unique on the root or `delivery_id` |
| a5_member_insert_wrong_trade | buy, gold, other party, other commodity, other DO, void member | `P0001 toolaah:net_immut`; the valid member commits |
| a5_member_trade_key_update | UPDATE `side`, `counterparty_id`, `commodity_id` of a member | `P0001 toolaah:net_immut` |
| a5_app_role_not_superuser_or_bypassrls | `pg_roles` | neither flag |
| a7_a15_invoice_line_on_issued_invoice | net line on issued / unissued; per-trade line on issued; UPDATE, DELETE, move in / out | `P0001 toolaah:invoice_issued`; commits; commits; `42501` |
| a8_insert_net_in_later_status | INSERT as FU, ST, CF, or with `fix_*` | `P0001 toolaah:net_immut` |
| a8_concurrent_credits_never_exceed_cap | two credits of 1500 on a short of 2000 (forced, then 20 races); 800 + 800 | one commits, the other `P0001 toolaah:net_immut`; both fit |
| a8_credit_on_closed_status | credit on PD, ST, FU, EF, Z | `P0001 toolaah:net_immut` |
| a16_shared_trade_shows_once | FR-157 report through `PgReportStore` (`REPORT_SQL` unchanged), two live nets share T | T in one date row, booked once |
| a19_net_e4_cap | `net_e4` 1e9 + 1; 1e9 | `23514 delivery_net_net_e4_check`; commits |
| a19_fix_rate_p_range | EF > EB with `fix_rate_p` 0, 1e9 + 1; 1, 1e9 | `23514 delivery_net_fix_rate_p_check`; commits |
| a20_member_without_do_stamp | member whose RELEASED allocation has `do_id IS NULL`; then stamped | `P0001 toolaah:net_immut`; commits |
| scope_gold_buy_non_do_unchanged | gold, buy, non-DO deliveries | 0 `delivery_net*` rows; `trade_delivery_v` = the 0209 formula |

## G-61-2 cases

The PRNG is a hand-written splitmix64 with the fixed seed `0x606100025eed0001`. Each run starts
with four cap cases (K = 1 with P = w = 1e9, so P * w = 1e18; K = 128 equal at the cap with P = W;
K = 128 unequal with P = 1, and with P = W - 1 plus a credit). The rest draw K (1 and 128 an eighth
of the time each, else uniform in 1..=128), the weights (equal, equal at the cap, unequal, one heavy
member) under W <= 1e9, P (W, 1, or uniform, sometimes 0) and, in a quarter of the cases, a credit
up to W - P split over two rows. The default test runs **10,000** such cases plus the 11 real nets;
the full test runs **1,000,000**.

The bulk cases run the view's own definition (`pg_get_viewdef('delivery_net_alloc_v', true)`) over
session temp tables named like the real ones, which `pg_temp` resolves first. Seeding 10^6 real nets
of up to 128 members (each with its trade and allocation) is not a test-sized fixture; the real-net
part checks the view object itself.

## Notes

- The REVOKEs of 0214 and 0215 are the first guard for UPDATE / DELETE / TRUNCATE on the net
  children and `invoice_line`, so those attacks are `42501`; the triggers under them are checked as
  enabled (`tgenabled = 'O'`).
- `trg_dn_insert` is a BEFORE trigger, so a live net with `net_e4 > 0` (a negative P) is rejected by
  it before the CHECK `delivery_net_extra_check` is evaluated; the test asserts the trigger token and
  that the CHECK exists.
- A16 reads the FR-157 report as merged: the net term (`pending_net::NET_TERM_SQL`, U2.65) is not
  wired into `REPORT_SQL` until CR-062.

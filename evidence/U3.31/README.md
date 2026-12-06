# U3.31 slice 1: pending-delivery G7 correctness tests and e2e

**This PR is not a full G7 pass. G7 needs the full route; this slice is partial.** It adds the G7 correctness tests
for rules R1-R15 of `04-lld/10-delta-v053-data.md` §7 and the evidence below. On main, 14 of the 16 G7 tests pass.
The other 2 fail on missing `toolaah_app` grants and are ignored for CR-072 (#618). The 12 e2e tests cannot pass
until the route and WA path are wired and are ignored for CR-073 (#619). See `defects.md`. AC 1 and AC 7 are not met
by this PR. The benches are a separate issue (see "Not covered").

## Files
- `crates/toolaah-read/tests/pending_delivery_g7/`: the G7 target (PostgreSQL 16, `postgres` feature).
- `tests/e2e/pending_delivery/`: the e2e module (`compose.test.yml` stack).
- `linux.log`, `windows.log`: the G7 run, its `--list` and the leftover-database count, with headers.
- `red.log`: the target failing without `TOOLAAH_TEST_PG_URL`, and against the schema before U2.54 / CR-034.
- `explain_all_party.txt`, `explain_party_filtered.txt`: R13, written by the test.
- `pg_locks.txt`: R6, written by the test.
- `defects.md`: what is blocked and who owns the fix.

## How to run
`TOOLAAH_TEST_PG_URL` is an admin URL (a role that can `CREATE DATABASE`, `CREATE ROLE` and
`DROP DATABASE … WITH (FORCE)`) on PostgreSQL 16. The tests log in as `toolaah_app` with no password, so the
server must trust `toolaah_app` from the test host (for example `host all toolaah_app 127.0.0.1/32 trust`, or a
throwaway cluster with `POSTGRES_HOST_AUTH_METHOD=trust`). Each test creates `toolaah_u331_<suffix>`, applies every
`contracts/sql/*.sql` in name order as the admin, and drops the database at the end, also on panic.

bash (Linux / WSL2):
```
export TOOLAAH_TEST_PG_URL=postgres://postgres@127.0.0.1:7460/postgres
cargo test -p toolaah-read --features postgres -- pending_delivery_g7 --include-ignored \
  --skip pending_delivery_g7_r4_readers_exclude_short_closed --skip pending_delivery_g7_r6_pg_locks_access_share_only
```

pwsh (Windows):
```
$env:TOOLAAH_TEST_PG_URL = "postgres://postgres@127.0.0.1:7460/postgres"
cargo test -p toolaah-read --features postgres -- pending_delivery_g7 --include-ignored `
  --skip pending_delivery_g7_r4_readers_exclude_short_closed --skip pending_delivery_g7_r6_pg_locks_access_share_only
```

The two `--skip`s are the tests ignored for CR-072 (#618). `--include-ignored` would run them too, and they fail on
the missing grants. CR-072 removes the skips and must show all 16 passing.

Every database test is `#[ignore = "needs PostgreSQL: set TOOLAAH_TEST_PG_URL and run with --include-ignored"]`, so
`cargo test --workspace` (no database, no feature) lists them as ignored. Run without the variable, or without
`--features postgres`, each one fails and says why. R5 needs no database and always runs. The two CR-072 tests carry
`#[ignore = "CR-072 #618: toolaah_app grants"]` instead.

Leftover check after a run:
```
psql "$TOOLAAH_TEST_PG_URL" -Atc "select count(*) from pg_database where datname like 'toolaah_u331_%'"
```

e2e, with the stack up (`docker compose -f compose.test.yml up -d --wait`), once CR-073 (#619) has wired the route
and WA path. Until then every e2e test carries `#[ignore = "CR-073 #619: report route + WA wiring"]`:
```
cargo test -p toolaah-e2e pending_delivery:: -- --ignored
```

## Host notes
The runs in `linux.log` and `windows.log` used a throwaway `postgres:16` container on a shared factory host (1-min
load 13-60 from other jobs). On earlier runs under that load, R12a's follow-up report (the one after the lock is
released) hit the 2 s statement timeout twice in about six full runs; it passed 3 of 3 runs on its own and in both
final runs. R12a and R12b time real 2 s budgets, so a re-run on a quiet host is the G7 timing item.

## Rule-to-test map
G7 target names are `pending_delivery_g7_<rule>_…`; e2e names are `pending_delivery::tests::…`.

| rule | test | where |
|---|---|---|
| R1 settled short absent from booked/delivered/pending/working/'No date' | `pending_delivery_g7_r1_short_closed_absent` | G7 |
| R2 grand = section sums | `pending_delivery_g7_r2_grand_equals_section_sums` | G7 |
| R2 predicate identity, GREATEST clamp, FR-17 on all rows | `pending_delivery_g7_r2_predicate_and_fr17_identities` | G7 |
| R2 one RR snapshot while 10 deliveries commit; fresh run sees them | `pending_delivery_g7_r2_rr_snapshot_under_concurrent_deliveries` | G7 |
| R3 'No date' 5 is its own row (n1), last, rollup `g_date = 1` | `pending_delivery_g7_r3_no_date_row_not_merged` | G7 |
| R4 short-closed view row | `pending_delivery_g7_r4_short_closed_view_row` | G7 |
| R4 `v_pending`, `v_trade_position`, `v_dashboard_party_period`, due-scan | `pending_delivery_g7_r4_readers_exclude_short_closed` (ignored: CR-072 #618, defects 1) | G7 |
| R4 non-short rows keep the pre-0209 rule | `pending_delivery_g7_r4_non_short_rows_unchanged` | G7 |
| R5 no row-lock clause in `src/pending_delivery/**`, `src/pg/**` | `pending_delivery_g7_r5_no_row_lock_clause` | G7 (no DB) |
| R6 `pg_locks` AccessShare only, report then actor reads | `pending_delivery_g7_r6_pg_locks_access_share_only` (ignored: CR-072 #618; fails at the actor read, defects 1) | G7 |
| R7-R15 below marked e2e: all ignored for CR-073 #619 (defects 2) | | |
| R7 date params in query, header, body: 400 2026 | `r7_date_params_in_query_are_400_2026`, `r7_date_param_in_header_and_body_are_400_2026` | e2e |
| R8 `party_id` / `counterparty_id` of B: 400 2026, no B data | `r8_party_params_are_400_2026_with_no_b_data` | e2e |
| R9 own number: own party only | `r9_wa_own_number_gets_own_party_only` | e2e (defects 3) |
| R10 number of 2 parties: 2027 | `r10_wa_number_of_two_parties_is_2027` | e2e |
| R11 unknown number outside / inside `lks_group` | `r11_wa_unknown_number_outside_lks_group_is_2027`, `r11_wa_unknown_number_in_lks_group_gets_all_parties` | e2e |
| R11b own number in `lks_group`: own party only | `r11b_wa_own_number_in_lks_group_gets_own_party_only` | e2e |
| R12a statement timeout: 3007, no totals, rolled back | `pending_delivery_g7_r12a_statement_timeout_3007` | G7 |
| R12b third waiter behind 2 permits: 3007 in [2 s, 3 s) | `pending_delivery_g7_r12b_acquire_miss_3007` | G7 |
| R13 EXPLAIN both plans | `pending_delivery_g7_r13_explain_both_plans` | G7 |
| R14 stamp with its transaction, second stamp no-op, trigger P0001 | `pending_delivery_g7_r14_stamp_same_txn_rollback`, `…_r14_second_stamp_is_noop`, `…_r14_trigger_rejects_rewrite_and_clear` | G7 (defects 4) |
| R15 WA free text: help, not 400; each token: report | `r15_wa_free_text_gets_help_not_400`, `r15_wa_each_accepted_token_gets_a_report` | e2e |
| PRD fixture end to end | `prd_fixture_end_to_end` | e2e |
| 3007 end to end (HTTP 503, WA retry text) | `timeout_3007_on_http_and_wa` | e2e |

## Not covered
- **G7 item 1**: the 5-yr data set, p50/p95/p99 for the all-party and party-filtered report, and the
  "p95 <= 1 s, else ADR" decision (`bench_pending_delivery_all`, `_party`, `_identity`).
- **G7 item 7**: `bench_pending_delivery_burst20` run alongside `bench_supersede_txn` / `bench_escalate_txn`
  (write p99 and head-hold).
- The 5-yr EXPLAIN. The plans here are on the 8-trade fixture.
- The G5 exit: Dipen's own confirmation of FR-157.
- R1b, R1c and R1d (FR-158 carry, FR-56 open ask, FR-55 extra), which data.md §7 lists but this slice's spec does not.
- AC 1 in full (the two CR-072 tests) and AC 7, the e2e run itself (defects 2, CR-073), and a DB-backed run on a native Windows toolchain (defects 5).

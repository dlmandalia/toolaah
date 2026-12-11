# CR-092 evidence

The gate change is `checks.sh.patch`, a unified diff of `factory/checks.sh` against origin/main
(`factory/**` is protected, so this branch does not edit it; a human applies the patch when landing
CR-092). `git apply --check evidence/CR-092/checks.sh.patch` succeeds on origin/main 90b132b6 and on
ffd390e3.

## How the gate logs were made

- Scratch worktree `/home/dipen/toolaah-wt/348-cr092-scratch`, detached at c2dc5a64 (origin/main
  90b132b6 plus the two CR-092 commits). CR-088 (#702), CR-089 (#701), CR-090 (#705) and PR #672 are
  already merged in that main, so nothing was cherry-picked. The patch was applied with `git apply`
  and never committed.
- Throwaway PG16: `docker run --rm --name cr092-pg -p 127.0.0.1:55480:5432
  -e POSTGRES_HOST_AUTH_METHOD=trust postgres:16 -c fsync=off -c synchronous_commit=off
  -c full_page_writes=off -c max_connections=300` (a single primary with no standby, the same settings
  as the gate's PG). The tests create their own roles and schemas.
- The URL file was read the way the gate reads it: `HOME` pointed at a temp dir whose
  `.config/toolaah/test-pg-url` held the throwaway URL (`CARGO_HOME`, `RUSTUP_HOME` and
  `FACTORY_PERF_LOCK` kept their real values, `TMPDIR` and `CARGO_TARGET_DIR` were per-run).
  `TOOLAAH_TEST_PG_URL`, `TOOLAAH_TEST_DB_URL`, `TOOLAAH_TEST_DB_STANDBY_URL` and `TOOLAAH_REQUIRE_PG`
  were unset in the calling shell, so everything came from the patched preflight. No log contains
  the URL.

| File | What | Result |
|---|---|---|
| `green.log` | patched `checks.sh` | exit 0, ends `toolaah checks passed`, 0 `SKIP` lines, 432 `test result: ok` |
| `red-failing-test.log` | as green, with `crates/toolaah-alloc/tests/pg/commit.rs:118` changed `600_000` to `600_001` in the scratch tree only | exit 101 at `commit::pg_commit_snapshot_happy` |
| `red-unreachable.log` | URL file pointing at 127.0.0.1:55481 (closed port) | exit 1 at the preflight, before any cargo step |
| `require-mode.log` | `env -u TOOLAAH_TEST_PG_URL -u TOOLAAH_TEST_DB_URL TOOLAAH_REQUIRE_PG=1 cargo test --locked -p toolaah-alloc --features postgres` in the job worktree | exit 101, 55 tests panic with `TOOLAAH_REQUIRE_PG=1: a pg test may not skip: SKIP pg: ...` |
| `windows.log` | the require-mode command from Windows PowerShell through `wsl -d Ubuntu` | exit 101, the same helper panic |
| `timing.md` | unpatched and patched `checks.sh`, back to back | +99 s |

## Crates the loop discovered

`cargo metadata --format-version 1 --no-deps --locked`, members with a `postgres` feature (16):

toolaah-alloc, toolaah-asks, toolaah-commodity, toolaah-core-bin, toolaah-delivery, toolaah-do,
toolaah-docs, toolaah-excess, toolaah-idem, toolaah-notes, toolaah-trade, toolaah-outbox,
toolaah-party, toolaah-read, toolaah-stock, toolaah-vault.

## Excluded tests (spec 5.6)

Each one is excluded by exact name (`-- --skip <name> --exact`) on the step that runs it, and named
with its owner in the patch's comment. All of them fail with `QUORUM_LOST` ("standby vps not streaming
in sync with flush lag <= 50 ms"): the toolaah-db quorum probe reads `pg_stat_replication` for the
synchronous standby `vps`, and a single PG16 has none. They fail the same way against the gate's own
PG (checked for `e2e_boot_flow`).

| Test | Crate / target | Step | Owner |
|---|---|---|---|
| `e2e_boot_flow` | toolaah-core-bin `e2e` | workspace, core-bin loop | PR #672 (U2.00q) |
| `AT_FR_79_a` | toolaah-core-bin `wire_docs` | workspace, core-bin loop | PR #672 (U2.00q real-PG boot of the wire tests) |
| `at_fr_15_a` | toolaah-core-bin `wire_stock_alloc` | workspace, core-bin loop | PR #672 (U2.00q) |
| `wire_stock_alloc_smoke` | toolaah-core-bin `wire_stock_alloc` | workspace, core-bin loop | PR #672 (U2.00q) |
| `db::at_nfr_8_a` | toolaah-db `db` | workspace | U1.1 (M01 quorum probe) |
| `db::at_nfr_18_a` | toolaah-db `db` | workspace | U1.1 |
| `db::db_errors_typed_zero_writes` | toolaah-db `db` | workspace | U1.1 |

Same-named tests elsewhere still run (`receipt::at_fr_15_a`, `append_chain::at_nfr_18_a`, the
core-bin `at_nfr_8_a` tests); `green.log` shows them `ok`.

## Gate PG precondition: no tables in `public`

The three toolaah-db tests above create `public.u1_1_*` scratch tables and drop them only when they
pass. A failed run leaves them behind (the gate's PG holds 27 of them today). With any table in
`public`, two pg tests whose setup applies `contracts/sql/0014_grants_roles.sql` at the same time
(`grant ... on all tables in schema public`) can fail with XX000 `tuple concurrently updated`. That
was seen here on core-bin `kinds::*` and `pending_delivery_route` tests until the leftover tables were
dropped; with `public` empty no later run hit that error. Before applying the patch, drop the leftover
`u1_1_*` tables from the gate PG's `public` schema. The exclusions above keep new ones from appearing.

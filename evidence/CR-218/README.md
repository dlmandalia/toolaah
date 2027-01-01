# CR-218 evidence: single_node PG tests, trade_alloc_sum lock expectation, PG16 in factory-checks

Base: `origin/main` `e6b814b3` (Merge PR #1022, CR-215; CR-217 PR #1015 is in it). Branch
`factory/469-cr-218-pg-tests`, PR [#1023](https://github.com/dlmandalia/toolaah/pull/1023).
Local runs are on the WSL2 host (kernel `6.6.87.2-microsoft-standard-WSL2`) from the job worktree.

Throwaway PG16: container `toolaah-cr218-pg16`, image `postgres:16`
(`postgres@sha256:ce81150802644ddfac1db4da9e63be6f2a3818aa6ee98a7a28838aeea65dc37a`), server
`16.16 (Debian 16.16-1.pgdg13+1)`, started with `-c track_commit_timestamp=on` on loopback port
`127.0.0.1:32787`, chosen by docker at run time (`-p 127.0.0.1::5432`, read with `docker port`).
It was removed afterwards (`docker rm -f toolaah-cr218-pg16`). No other container was used.

```
docker run -d --name toolaah-cr218-pg16 -e POSTGRES_USER=postgres -e POSTGRES_HOST_AUTH_METHOD=trust \
  -p 127.0.0.1::5432 postgres:16 -c track_commit_timestamp=on
docker port toolaah-cr218-pg16 5432
export TOOLAAH_TEST_DB_URL=<url> TOOLAAH_TEST_PG_URL=<url>   # plus require mode = 1, the rust-pg-all env
```

`<url>` is `postgres://postgres@127.0.0.1:<port>/postgres` (redacted in every log).

| Log | Command | What it shows |
|---|---|---|
| `red.log` | On the base, before any edit: the three spec AC 4 commands (below) | 13 `QuorumLost` failures and `allocation read` in R6. |
| `pg_locks.txt` | Copy of `evidence/U3.31/pg_locks.txt` written by the red R6 run on the base, then `git checkout -- evidence/U3.31` | The report backend holds `trade`, `trade_alloc_sum`, `trade_delivery_v` (and their indexes, `ask`, `delivery_net*`), all `AccessShareLock`, plus its `virtualxid` `ExclusiveLock`. No `allocation` or `bar`. The green run's capture has the same rows. |
| `green.log` | The same three commands after the fix | All 14 tests `ok`, no `SKIP`. |
| `rust-pg-all.log` | The `ci.yml` `rust-pg-all` step "Tests of every postgres-feature crate" extracted verbatim from the workflow (same crate loop, `--include-ignored`, same core-bin skip list) and run with `bash -e` | `failed crates: toolaah-core-bin toolaah-outbox`. None of the 14 fails. See "Other failures". |
| `core-bin-no-fail-fast.log` | The same step for `toolaah-core-bin` only, with `cargo test --no-fail-fast` added so every failing test binary is listed | `ledger_pg`, `notes_pg`, `wire_read_mount`, `wire_wa_flow`, `wire_wa_media` fail. See "Other failures". |
| `checks.log` | `bash factory/checks.sh` with the PG env above. `~/.config/toolaah/test-pg-url` (which checks.sh prefers, and which points at a non-throwaway local PG) is bind-mounted to a file holding the throwaway URL inside `unshare -rm`, so only the throwaway is used | Fails inside `cargo test --workspace --locked` on `toolaah-core-bin --test ledger_pg` (`QuorumLost`), before the pg-tests preflight. No `pg-tests: PostgreSQL reachable` and no `toolaah checks passed`. |
| `ci-factory-checks.log` | `gh api repos/dlmandalia/toolaah/actions/jobs/164571997090/logs > job.log; grep -E "$pat" job.log` | The PR's factory-checks run [53145285081 / job 164571997090](https://github.com/dlmandalia/toolaah/actions/runs/53145285081/job/164571997090) starts the postgres:16 service (healthy), then fails the same way as `checks.log`: `ledger_pg` 7 x `QuorumLost`. The preflight line is never reached. |

The three AC 4 commands:

```
cargo test --locked -p toolaah-core-bin --features postgres --test app_deps -- --include-ignored
cargo test --locked -p toolaah-trade --features postgres --test pg -- --include-ignored cut:: in_tx::
cargo test --locked -p toolaah-read --features postgres --test pending_delivery_g7 -- --include-ignored pending_delivery_g7_r6_pg_locks_access_share_only
```

None of the three crates has a `pg-tests` feature (`cargo metadata`), so `postgres` is used, as the
`ci.yml` loop does.

## The 14 tests

| Test | Before (`red.log`) | After (`green.log`) |
|---|---|---|
| core-bin `app_deps` `outbox_enqueues_a_row_in_a_pg_tx` | FAILED, QuorumLost | ok |
| core-bin `app_deps` `settings_load_latest_and_set_adds_a_version_row` | FAILED, QuorumLost | ok |
| trade `cut::pg_cut_store_below_delivered_is_released_locked` | FAILED, QuorumLost | ok |
| trade `cut::pg_cut_store_missing_trade_is_not_found` | FAILED, QuorumLost | ok |
| trade `cut::pg_cut_store_no_allocations_lowers_qty` | FAILED, QuorumLost | ok |
| trade `cut::pg_cut_store_partial_reversal_newest_first` | FAILED, QuorumLost | ok |
| trade `cut::pg_cut_store_stale_version_is_version_stale` | FAILED, QuorumLost | ok |
| trade `in_tx::pg_create_in_tx_commit_writes_trade_event_probe` | FAILED, QuorumLost | ok |
| trade `in_tx::pg_create_in_tx_duplicate_is_duplicate_held_and_tx_usable` | FAILED, QuorumLost | ok |
| trade `in_tx::pg_create_in_tx_qty_packages_none_is_null` | FAILED, QuorumLost | ok |
| trade `in_tx::pg_create_in_tx_qty_packages_some_is_stored` | FAILED, QuorumLost | ok |
| trade `in_tx::pg_create_in_tx_rollback_by_drop_leaves_nothing` | FAILED, QuorumLost | ok |
| trade `in_tx::pg_create_in_tx_same_row_as_rest` | FAILED, QuorumLost | ok |
| read `pending_delivery_g7_r6_pg_locks_access_share_only` | FAILED, `allocation read` (locks.rs:39) | ok |

## Other failures (Requirement 13; not skipped, ignored or loosened)

On `origin/main`, `cargo test -p toolaah-core-bin` stopped at the first failing binary, `app_deps`
(`evidence/CR-217/ci-rust-pg-all.log`), which hid the binaries after it. With `app_deps` green,
these come next. All are outside this issue's owned_paths:

1. `toolaah-core-bin` `tests/ledger_pg.rs`: `append_then_head`, `invalid_json_is_validation_with_no_write`,
   `prod_deps_builds_and_setting_set_appends`, `reverse_and_verify`, `reverse_missing_is_not_found`,
   `rollback_leaves_no_trace`, `verify_detects_tamper`: `Error { code: QuorumLost, detail: "standby vps
   not streaming in sync with flush lag <= 50 ms" }` at `ledger_pg.rs:69:32` / `:316:10`. Same cause
   as `app_deps`: `pg()` at `ledger_pg.rs:27` builds `DbConfig::new(..)` (vps). This binary fails the
   PR's factory-checks (`ci-factory-checks.log`) and local `checks.log` inside
   `cargo test --workspace`, so checks.sh never reaches the pg-tests preflight.
2. `toolaah-core-bin` `tests/notes_pg.rs`: `notes_pg_qty_cut_confirm_settlement_and_note_through_the_router`:
   `assertion left == right failed: {"code":"QUORUM_LOST",...}` at `notes_pg.rs:297:5`.
3. `toolaah-core-bin` `tests/wire_read_mount.rs`: `read_routes_answer_from_db`, `metrics_rss_writes_a_row`:
   `MockSettings::get("features.sheet"): No matching expectation found` (`contracts/ports/src/service.rs:149:30`).
4. `toolaah-core-bin` `tests/wire_wa_flow.rs`: 17 tests (`cr165_*`, `cr166_*`, `cr175_*`, `cr176_*`,
   `wire_wa_flow_*`): `claim not DONE: Some(("IN_PROGRESS", None))` at `wire_wa_flow.rs:348:13`.
5. `toolaah-core-bin` `tests/wire_wa_media.rs`: `cr177_wired_flow_has_the_file_path`:
   `Some(("IN_PROGRESS", None))` at `wire_wa_media.rs:536:13`.
6. `toolaah-outbox` `m21_handoff_bench` (`--include-ignored`, rust-pg-all only): `bench::t5_t6`
   (p99 206.43 ms over the 50 ms cap), `bench::t6_release` (p99 243.76 ms over 55 ms),
   `bench::gate_close_20` (p99 303.46 ms over 100 ms, `invariant_violations: 0`). t5_t6 and
   t6_release also fail on main (`evidence/CR-217/ci-rust-pg-all.log`). gate_close_20 passed on
   main's CI runner; locally it is a timing miss on a loaded host. Out of scope per the spec.

Items 1 to 5 are real test defects the PG env exposes. Items 1 and 2 have the same fix as this
issue (single_node `DbConfig` in the test), but the files are not in owned_paths and the spec puts
"any test not named above, even where it also builds a vps config" out of scope.

## factory-checks on the PR

Run [53145285081 / job 164571997090](https://github.com/dlmandalia/toolaah/actions/runs/53145285081/job/164571997090)
(head `3397bcce`): the postgres:16 service starts and is healthy, then `cargo test --workspace`
fails on `ledger_pg` (item 1). Its log has no `pg-tests: PostgreSQL reachable` line, because the
preflight runs after the workspace tests. AC 9 was not met in round 1; see "Round 2" below.

## Round 2 (Lakshmana ruling, ADR-052 addendum, 2027-01-02 00:18)

The ruling widened owned_paths by five files: `crates/toolaah-core-bin/tests/ledger_pg.rs`,
`notes_pg.rs`, `wire_read_mount.rs`, `wire_wa_flow.rs`, `wire_wa_media.rs`.

- `ledger_pg` (`pg()`), `notes_pg` (the router-flow `PgDb`), `wire_wa_flow` (`Harness::new`) and
  `wire_wa_media` (`pg_state`, `Wired::new`): `let mut cfg = DbConfig::new(..); cfg.standbys_needed = 0;`.
  The lazy unreachable-URL `PgDb`s (wiring-only, no connection) are unchanged. Every assertion is kept,
  claim `DONE` and the exactly-once `msg_claim` checks included. `wire_wa_media`'s module doc no
  longer says the claim closes need a sync standby.
- `wire_read_mount` `db_app`: `Settings` is `sheet_unset_settings()`, a strict `MockSettings` whose only
  expectation is `get("features.sheet")` answering NOT_FOUND (the unset default, as `MapSettings` and
  `PgSettingRows` answer a missing key). Any other key has no expectation and panics. The sheet feature
  is not enabled.

Throwaway PG16: container `toolaah-cr218r2-pg16`, same image digest and server `16.16`, started with
`-c track_commit_timestamp=on` on `127.0.0.1:32788` (chosen by docker, `-p 127.0.0.1::5432`), removed
afterwards with `docker rm -f`.

| Log | Command | What it shows |
|---|---|---|
| `r2-red.log` | Before the round-2 edits: `cargo test --locked --no-fail-fast -p toolaah-core-bin --features postgres --test ledger_pg --test notes_pg --test wire_read_mount --test wire_wa_flow --test wire_wa_media -- --include-ignored` | 28 failures: ledger_pg 7 `QuorumLost`, notes_pg 1, wire_read_mount 2 (`features.sheet` no expectation), wire_wa_flow 17 and wire_wa_media 1 (claim not DONE). |
| `r2-green.log` | The same command after the edits | ledger_pg 7, notes_pg 5, wire_read_mount 4, wire_wa_flow 18, wire_wa_media 6 passed, 0 failed, no `SKIP`. |
| `r2-rust-pg-all.log` | The `ci.yml` `rust-pg-all` step, extracted verbatim, with only `--no-fail-fast` added to its `cargo test`, `bash -e` | Exit 0: every postgres-feature crate passes, the `m21_handoff_bench` benches included (`t5_t6`, `t6_release`, `gate_close_20` ok on this run). No `FAILED`, no `SKIP`. |
| `r2-workspace-no-fail-fast.log` | `cargo test --workspace --locked --no-fail-fast` with the PG env | 2 targets fail: `-p toolaah-db --test db` (item 7 below) and `-p toolaah-e2e --lib` (only the untracked operator holdout's checks; their output is omitted from the log). Every core-bin binary passes. |
| `r2-toolaah-db.log` | `cargo test --locked -p toolaah-db --test db` with the PG env | Item 7 on its own: 4 `QuorumLost`. |
| `r2-checks.log` | Branch `bash factory/checks.sh`, with `HOME` pointing at a temp dir whose `.config/toolaah/test-pg-url` holds the throwaway URL (checks.sh prefers that file; the real one points at a non-throwaway PG) | Fails inside `cargo test --workspace` on `toolaah-core-bin --test e2e` `kinds::ac6_each_worker_claims_only_its_kind`: `tuple concurrently updated` at `tests/common/mod.rs:333` (item 8, a flake). |
| `r2-ci-factory-checks.log` | `gh api repos/dlmandalia/toolaah/actions/jobs/164705187486/logs`, grepped | PR factory-checks run [53187556699 / job 164705187486](https://github.com/dlmandalia/toolaah/actions/runs/53187556699/job/164705187486) (head `20987463`): the five widened binaries pass; `cargo test --workspace` then fails on `toolaah-db --test db` (item 7). The preflight line is not reached. |

Round-1 items 1 to 5 are fixed. Item 6 (benches) passed locally this round.

### Remaining failures (not skipped, ignored or loosened)

7. `toolaah-db` `tests/db/main.rs`: `db::at_nfr_8_a` (`main.rs:201:36`), `db::at_nfr_18_a` (`:249:61`),
   `db::db_errors_typed_zero_writes` (`:300:61`), `db::cr_157_fetch_text` (`:406:61`):
   `Error { code: QuorumLost, detail: "standby vps not streaming in sync with flush lag <= 50 ms" }`.
   Its `config(env)` (`main.rs:81`) builds `DbConfig::new(..)` (vps) for the `compose.test.yml` pair;
   with `TOOLAAH_TEST_DB_URL` on a standalone PG16 these 4 fail. `toolaah-db` has no `postgres`
   feature, so `rust-pg-all` never runs it; `factory-checks` does, through `cargo test --workspace`.
   The crate is byte-for-byte as on main (`git diff origin/main -- crates/toolaah-db` is empty), so it
   fails the same way on main. The file is outside owned_paths, and spec AC 3 requires that diff to
   stay empty. **This blocks AC 7 and AC 9.**
8. `toolaah-core-bin` `tests/e2e` `kinds::ac6_each_worker_claims_only_its_kind`: `PgDatabaseError
   "tuple concurrently updated"` in `common/mod.rs:333` (parallel `full_db` migrations). It failed in
   one local checks.sh run and passed in the local no-fail-fast workspace run and in the PR's
   factory-checks. It is already in `rust-pg-all`'s skip list (U2.00q defect 7). Outside owned_paths.

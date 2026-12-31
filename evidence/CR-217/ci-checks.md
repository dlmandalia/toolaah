# CR-217: the six checks, draft PR #1015 against main 73e80b75

PR runs are on `4466512e`, which has the same workflows and code as the final branch head (the
later commits add evidence only, plus an LF-checkout probe that was reverted, see the notes).
Main runs: `ci` 52954767898 and `factory-checks` 52954767735, both on `73e80b75`. `ui-fidelity`
runs on `pull_request` only, so main has no run; the main column gives the run on `6929b87c`, the
head of #1009 that merged as `73e80b75`.

| Check | PR result | PR run | Main result (73e80b75) |
|---|---|---|---|
| `rust (ubuntu-latest)` | success; `s06_diff_scope ... ok` | [52965479648 / job 163988400739](https://github.com/dlmandalia/toolaah/actions/runs/52965479648/job/163988400739) | failure: `s06_diff_scope` FAILED, CR-206e commit missing in the shallow clone ([52954767898 / job 163952862138](https://github.com/dlmandalia/toolaah/actions/runs/52954767898/job/163952862138)) |
| `rust (windows-latest)` | failure: check and clippy `-D warnings` pass (no "method `base` is never used", no "unused import"). `cargo test` then fails in `toolaah-alloc` `commit_lock_lint` (5 `static_lint::commit_lock_lint_fail_*` tests, "fixture anchor ... must occur once in commit.rs": CRLF checkout). It stops before `toolaah-e2e`, so `s06_diff_scope` does not run on Windows. Same result on the head run, see "Windows and AC 2" below; tracked in [#1016](https://github.com/dlmandalia/toolaah/issues/1016) | [52965479648 / job 163988400850](https://github.com/dlmandalia/toolaah/actions/runs/52965479648/job/163988400850) | failure: clippy "method `base` is never used" ([52954767898 / job 163952861667](https://github.com/dlmandalia/toolaah/actions/runs/52954767898/job/163952861667)) |
| `rust-pg` | success (the lapse limit test passes, see the timing table) | [52965479648 / job 163988400733](https://github.com/dlmandalia/toolaah/actions/runs/52965479648/job/163988400733) | failure: the lapse limit test failed a state assertion at `crates/toolaah-outbox/tests/pg/lapse.rs:134` (`("CLAIMED", 0)` vs `("NEW", 1)`), not a timing cap ([52954767898 / job 163952862181](https://github.com/dlmandalia/toolaah/actions/runs/52954767898/job/163952862181)) |
| `rust-pg-all` | failure: the new step prints `track_commit_timestamp=on`. `bench::gate_close_20 ... ok`, so `toolaah-outbox` passes. `failed crates: toolaah-read toolaah-core-bin toolaah-trade` (`cut::*`, `in_tx::*` and others, not CR-217 items) | [52965479648 / job 163988400387](https://github.com/dlmandalia/toolaah/actions/runs/52965479648/job/163988400387) | failure: `gate_close_20 needs track_commit_timestamp=on`. `failed crates: toolaah-read toolaah-core-bin toolaah-trade toolaah-outbox` ([52954767898 / job 163952862231](https://github.com/dlmandalia/toolaah/actions/runs/52954767898/job/163952862231)) |
| `factory-checks` | failure: `s06_diff_scope ... ok` and `cargo test --workspace` passes. `factory/checks.sh` then stops at its CR-079 pg-tests preflight (`pg-tests: TOOLAAH_TEST_PG_URL (and TOOLAAH_TEST_DB_URL) is unset or empty`). The job has no PostgreSQL. With the ADR-052 postgres:16 service (head run [53028303205 / job 164198192750](https://github.com/dlmandalia/toolaah/actions/runs/53028303205/job/164198192750), `9a260e69`) it fails earlier, see "factory-checks and AC 9" below | [52965479436 / job 163988399387](https://github.com/dlmandalia/toolaah/actions/runs/52965479436/job/163988399387) | failure: `s06_diff_scope` FAILED, shallow clone ([52954767735 / job 163952861736](https://github.com/dlmandalia/toolaah/actions/runs/52954767735/job/163952861736)) |
| `ui-fidelity` | failure: "Install and start the app" prints `app up after 2s` and the gate step runs. The gate then fails with `locator.hover: Timeout 30000ms exceeded` waiting for `#loginForm button.primary`, because the built app has no login form. This is a real UI difference, recorded here and not worked around. Same on head run [53028303202 / job 164198193269](https://github.com/dlmandalia/toolaah/actions/runs/53028303202/job/164198193269); split into [#1017](https://github.com/dlmandalia/toolaah/issues/1017) (CR-220) | [52965479409 / job 163988399585](https://github.com/dlmandalia/toolaah/actions/runs/52965479409/job/163988399585) | failure: `npm error Missing script: "dev"`, "app did not open port 5173 within 120 s" ([52926102397](https://github.com/dlmandalia/toolaah/actions/runs/52926102397)) |

## Timing benches on the PR

| Test | Job | PR result |
|---|---|---|
| `bench::t6_release` | `rust-pg-all` | passed (`ok`) in 52965479648 and 52967986772 |
| `bench::t5_t6` | `rust-pg-all` | passed (`ok`) in 52965479648 and 52967986772 |
| `lapse::pg_expire_leases_limit_and_skip_locked` | `rust-pg`, `rust-pg-all` | passed (`ok`) in both jobs of 52965479648 and 52967986772 |

None failed, so there is no p99 or cap to report. In `rust-pg` the two `bench::*` tests are
`ignored` (that job passes `--include-ignored` only to `raw_sql_query_escalate`).

## Windows and AC 2 (ADR-052 addendum, 2027-01-01, option (a))

AC 2 is narrowed: `s06_diff_scope` must pass in `rust (ubuntu-latest)` and `factory-checks`, and
no log may contain "missing from this clone". On `rust (windows-latest)`, a missing
`s06_diff_scope ... ok` does not block CR-217 only when Windows stops earlier on `toolaah-alloc`
`commit_lock_lint` (CRLF checkout) or `toolaah-core-bin` `pending_delivery_route_body_cap_is_413`
(status 0). Both Windows failures are tracked in
[#1016](https://github.com/dlmandalia/toolaah/issues/1016) (CR-219). Windows CI is not green on
this PR.

| Run | Commit | Windows result |
|---|---|---|
| [52965479648 / job 163988400850](https://github.com/dlmandalia/toolaah/actions/runs/52965479648/job/163988400850) | `4466512e` | check and clippy pass; `cargo test` fails in `toolaah-alloc` `commit_lock_lint` (5 `commit_lock_lint_fail_*`, "fixture anchor ... must occur once in commit.rs", CRLF checkout) |
| [52967986772 / job 163996711071](https://github.com/dlmandalia/toolaah/actions/runs/52967986772/job/163996711071) | `81825f24` (LF probe, reverted) | `commit_lock_lint` passes; `cargo test` fails in `toolaah-core-bin` `pending_delivery_route_body_cap_is_413` (status 0, expected 413) |
| [52978054399 / job 164030104873](https://github.com/dlmandalia/toolaah/actions/runs/52978054399/job/164030104873) | `4eb7ce6c` | same as `4466512e`: check and clippy pass; `cargo test` fails in `toolaah-alloc` `commit_lock_lint` (5 failed), before `toolaah-e2e` |

On the same head run, `s06_diff_scope ... ok` is in `rust (ubuntu-latest)` (job 164030104897) and
`factory-checks` (run 52978054370, job 164030103926). None of the four `rust`, `rust-pg-all` and
`factory-checks` job logs contains "missing from this clone", "is never used" or "unused import".
The Windows failure is one of the two the ruling allows, so it does not block CR-217.

## factory-checks and AC 9 (ADR-052 addendum, 2027-01-01)

`factory-checks.yml` now has the `postgres:16` service and the job `env`
(`TOOLAAH_TEST_PG_URL`, `TOOLAAH_TEST_DB_URL`, `TOOLAAH_REQUIRE_PG: "1"`) of `rust-pg-all`, and
`bash factory/checks.sh` is still the last step (`1ca874b0`). **AC 9 is not met.** On run
[53028303205 / job 164198192750](https://github.com/dlmandalia/toolaah/actions/runs/53028303205/job/164198192750)
(`9a260e69`) the job fails inside `cargo test --workspace --locked`, before the checks.sh pg-tests
preflight, so the log has no `pg-tests: PostgreSQL reachable` line. With the PG env set for the
whole job, the DB tests of `toolaah-core-bin` `app_deps` now run (they print `SKIP db` without it),
and `outbox_enqueues_a_row_in_a_pg_tx` and `settings_load_latest_and_set_adds_a_version_row` fail
with `QuorumLost: standby vps not streaming in sync with flush lag <= 50 ms`. That is the
`toolaah-db` quorum pre-check (ADR-006), which needs a synchronous standby named `vps`; CI has one
PostgreSQL. `rust-pg-all` fails on the same error in the same tests (and in `toolaah-read` and
`toolaah-trade`). Cargo stops at the first failing crate, so later crates did not run here.

## ui-fidelity and #1017

The app is served (`app up after 2s`) and the gate runs. It fails only on the `#loginForm`
timeout: `toolaah-ui` has no login in v1, and every screen in the fidelity config starts at the
prototype login. Per the ADR-052 addendum this failure is split into
[#1017](https://github.com/dlmandalia/toolaah/issues/1017) (CR-220) and does not block CR-217. No
timeout or threshold changed.

## Notes

- Probe run 52967986772 on `81825f24` added `git config --global core.autocrlf false` before
  the `rust` checkout. On Windows, `commit_lock_lint` then passed, and `cargo test` failed next on
  `toolaah-core-bin` `pending_delivery_route_body_cap_is_413` (status `0`, expected `413`), still
  before `toolaah-e2e`. The step is outside the spec and was reverted in `519783d9`. The excerpts
  are in `ci-rust-windows.log`.
- No PR job log contains "missing from this clone", "method `base` is never used" or
  "unused import".

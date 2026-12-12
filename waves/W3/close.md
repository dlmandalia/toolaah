# W3 wave close

U3.00 W3 integrator, 2026-12-12. Checklist from `.claude/agents/merger.md`
"Wave-close checklist" (lines 42-49), same order and wording. `[x]` = met,
with evidence. `[ ]` = not met, with `missing:` and `owner:`. `[N/A]` = does
not apply to W3, with reason and source.

Read at `origin/main` = `ff8a1d705e6f18922b489e8f9715e0714d566bd3` (`ff8a1d70`, merge of
`factory/357-cr-118-d-601`, PR #780, 2026-12-12 08:42 +0530). Commands ran on
2026-12-12 (06:45 to 10:10 IST): first against `8366a31b` (U3.12d, PR #774),
then re-run against `ff8a1d70` after `origin/main` moved; where a value comes
only from the `8366a31b` run the item says so. The only change between them is
PR #780 (`git diff --name-only 8366a31b ff8a1d70`:
`crates/toolaah-core-bin/src/app.rs`, `crates/toolaah-core-bin/tests/app_config.rs`,
`evidence/CR-118/defects.md`, `evidence/CR-118/linux.log`). Worktree
`/home/dipen/toolaah-wt/360-u3-00-w3-integrator` (Windows path
`\\wsl.localhost\Ubuntu\home\dipen\toolaah-wt\360-u3-00-w3-integrator`). The
last W3 unit merge is `8366a31b` (U3.12d). Merge order:
`waves/W3/queue.md`. CRs: `waves/W3/cr/INDEX.md`. Image digests:
`release/rc-digests.md`.

Issue test names, mapped to this checklist (shown as evidence, not test code):
- `all_wave_issues_merged_green` -> item 1 (every wave issue merged or needs-human).
- `holdout_gate_green_on_main` -> item 2 (`main` green, full gate + hidden-gate).
- `check_owned_paths_PASS` -> item 3 (`check_owned_paths.py` PASS, no open send-backs).

## Checklist

- [ ] Every wave issue merged or `factory:needs-human` with the decision recorded (Dipen via Hanuman for money/tax/scope/go-live; Lakshmana rule for technical).
  - Merged: 32 W3 unit ids, rows 1-32 of `waves/W3/queue.md`; every one of their PRs is `MERGED` (`gh pr view`), and every merge commit is an ancestor of `ff8a1d70`. U4.01 (`wave:3` label) merged too (PR #773, `dba26028`).
  - `gh issue list --label wave:3 --state open --limit 100` -> 9 issues (62 `wave:3` issues in all):
    ```
    779 CR-122 — D-602b: real M38 Postgres slots (notes postgres feature, CutStore, hash rule, settle jids)
    778 CR-121 — D-604: HTTP read surface for a trade's silver peti count and allotted bars
    777 CR-120 — D-603: `POST /v1/test/clock` on core and bridge (feature `test-clock`, role `test`)
    776 CR-119 — D-602: mount the M25 notes router and set the M38 slots (`wire::notes::wire` is a no-op)
    659 Follow-up CR-077: spec/LLD for U4.01 should say wsl -d Ubuntu -e bash, not --
    538 U4.02 — Release: go-live (backup, real-data import, rollback, plain-English checklist)
    166 U3.02a latency harness + code and file paths (P)
    164 U3.01 golden WA replay run + report (P)
    163 U3.00 W3 integrator (merger): shared files, merge order, wave close
    ```
  - Per open issue, other than #163 (this issue):
    - #164 U3.01: merged under its own job (PR #308, `c21402dd`, queue row 14). The open issue is stale; its last comment is the factory "holdout lane" note. Counts as merged.
    - #166 U3.02a: merged under its own job (PR #755, `d71e48b3`, queue row 19); same stale state. Counts as merged.
    - #776-#779 CR-119 to CR-122 (U3.22 findings D-602 to D-604, `evidence/U3.22/defects.md`): not merged. #776 job `358-cr-119-d-602` and #778 job `359-cr-121-d-604` `stage: build`, `pr: null`; #777 and #779 have no job. (#775 CR-118 closed 2026-12-12 03:12 UTC with PR #780, `ff8a1d70`; `waves/W3/cr/INDEX.md`.) None is labelled `factory:needs-human`. Gap; owner: each CR's job (#777, #779: the merger queues a job).
    - #538 U4.02 (labels `wave:3,release`): no factory job, no comments, not labelled. Gap; owner: U4.02 (go-live is a Dipen-via-Hanuman decision).
    - #659 Follow-up CR-077: job `318-follow-up-cr-077` `stage: rejected`; intake REJECT comment 2026-12-07 02:53 UTC: "Every tracked file that describes the wrappers already says `-e`; there is nothing left for a pull request to change." The issue stays open with a recorded reason but is neither merged nor `factory:needs-human`. Gap; owner: merger (close it on the recorded REJECT).
  - Rejected units, each with its recorded decision (detail in `waves/W3/queue.md` "Units that did not merge"):
    - U3.02 (#165) and U3.12 (#178): umbrellas with `owned_paths: []`; intake REJECT, issues closed `COMPLETED` 2026-12-12 01:12 UTC. Their scope is the split units U3.02a-c and U3.12a-d, all merged. Counts as decided (no PR possible).
    - U3.16-U3.20 (#186-#190): closed `NOT_PLANNED` 2026-11-28, factory comment quoting "Hanuman CEO rulings 28-11 11:40 IST (ADR-024): if no matching D-<nnn> block exists in 04-lld/03-w3.md §2, close this issue. Do not invent defects." No defect names any slot (`grep -rnE 'U3\.(1[6-9]|20)\b' defects/` -> nothing). Counts as decided (Hanuman, scope).
  - Defects with no fix unit: `defects/` at `ff8a1d70` holds 136 `D-*.md` files, all `status: open`, and no `D-*-fix.md`. `04-lld/03-w3.md` §2: "Lakshmana groups defects by `files:`; one fix unit per disjoint file set (U3.16-20 first, then queue)". The slots are closed and no grouping or fix unit exists.
  - `gh issue list --label factory:needs-human --state open`:
    ```
    654 CR-075 D-1: prototype lacks Receipts entry form (ui-fidelity decision)
    647 Follow-up CR-063 (c): stray untracked holdout test directory found in job worktree (ADR-009)
    576 U2.13a — live AC 4-7 re-run on a quiet host after CR-057/058/059
    ```
    None is a `wave:3` issue.
  - missing: #776-#779 (CR-119 to CR-122), #538 (U4.02) and #659 are neither merged nor `factory:needs-human` with a recorded decision. owner: each issue's job (send-back / queue); Dipen via Hanuman for U4.02 (go-live); merger to close #659 and the stale #164 / #166.
  - missing: fix units for the 136 open `defects/D-*.md`. owner: Lakshmana (grouping per `04-lld/03-w3.md` §2), then one fix unit per file set; Lakshmana may mark any `wontfix`.
- [ ] `main` green: full gate + hidden-gate on the merge commit; Linux + Windows.
  - Linux at the read-at code: `bash factory/checks.sh` (the committed script) on this branch after merging `origin/main` (head `c472797e` = `ff8a1d70` plus the four docs files of this PR, which no test reads), in this worktree:
    - 2026-12-12 09:49-09:55 IST, load 2-20 (other factory runners started during the run): exit 101 on one wall-clock test, `toolaah-ai-adapter --test codex` `codex::codex_cold_start_misses_cap_warm_helper_fits` (`toolaah-ai-adapter/tests/codex/main.rs:543`, `left: Exhausted`, `right: Ok`).
    - 09:59:04-10:01:12 IST, 1-min load 7.49 at start (sampled 6.2-8.4 during the run, 12.3 at the end): **exit 0**. 286 test-result lines, 2797 passed, 0 failed, 234 ignored; `codex_cold_start_misses_cap_warm_helper_fits ... ok`, `cr_101_bind_compose::check::check_compose_rules_still_green ... ok`, `pg-tests: PostgreSQL reachable`, last line `toolaah checks passed`.
    - These are wall-clock tests; the result depends on host load. One green local run is recorded; it is not CI and not the full gate (below).
  - Linux at `8366a31b` (before PR #780): `bash factory/checks.sh` (the committed script, run in this worktree 2026-12-12 07:09:42-07:53:01 IST) -> exit 101. `cargo check --workspace --locked` finished in 1m 19s; `cargo test --workspace --locked` built in 30m 08s, then 111 test-result lines, 1400 passed, 1 failed, 182 ignored. The script stops at the first failure, so the pg-tests, clippy and `toolaah-ui` steps did not run. The failure, in `toolaah-e2e --lib`:
    ```
    test cr_101_bind_compose::check::check_compose_rules_still_green ... FAILED
    assertion `left == right` failed: deploy/healthchecks/test.sh failed:
    FAIL AT-NFR-21-a: check-toolaah-ai-adapter.sh hang: took 7043 ms
    test result: FAILED. 140 passed; 1 failed; 108 ignored; 0 measured; 0 filtered out; finished in 351.77s
    error: test failed, to rerun pass `-p toolaah-e2e --lib`
    ```
    This is the open defect D-508 (`defects/D-508.md`: "check-toolaah-ai-adapter.sh hang: took 5910 ms", found by U3.08). The host was loaded during the run (`uptime` 1-min load 22-35 with other factory jobs), and the check is a wall-clock bound, so it may pass on a quiet host; it is red here.
  - Factory gate script (`/mnt/c/toolaah/factory/checks.sh`, the main checkout's working copy, which differs from the committed file: `diff` shows local pg-URL, clippy and UI-mirror changes) on this branch's head (`8366a31b` plus these four docs files): first run 2026-12-12 07:54-08:21 IST exit 101, 2 timeouts in `toolaah-e2e --lib` (`notes::tests::chunked_body_is_joined`, `notes::tests::malformed_reply_is_an_error`, `tests/e2e/notes/tests.rs` lines 126, 149; load 11-20); re-run 08:22-08:28 IST exit 0, 273 test-result lines, 2557 passed, 0 failed, 227 ignored, clippy and `toolaah-ui` build passed, last line `toolaah checks passed`. The `toolaah-e2e` wall-clock tests pass or fail with host load; one green run of an uncommitted script is not a green `main`. Again at `ff8a1d70` (head `c472797e`) 10:01:59-10:03:37 IST, load 6.6 at start: exit 0, 274 test-result lines, 2571 passed, 0 failed, 227 ignored.
  - CI on push of `ff8a1d70` (`gh run list --commit ff8a1d705e6f18922b489e8f9715e0714d566bd3`): `ci` run 48923760697 `failure`, `factory-checks` run 48923760712 `failure` (on `8366a31b` before it: 48882068983, 48882068835, the same). None of their jobs started: `rust-pg-all (ubuntu-latest, postgres:16)`, `rust (ubuntu-latest)`, `rust-pg (ubuntu-latest, postgres:16)`, `rust (windows-latest)` and `factory-checks` each have 0 steps and the annotation "The job was not started because recent account payments have failed or your spending limit needs to be increased." (`gh api repos/dlmandalia/toolaah/check-runs/<job id>/annotations`). The W2 billing blocker stands. The last `ci` success on `main` is still run 46036454304 at `03e04de3` (2026-11-27). ADR-023 (`decisions/ADR-023-local-proof-not-paid-actions.md` line 13) makes the local gate the merge bar while Actions is unpaid; it does not make CI green.
  - `ci-win-selfhosted.yml`: run 48764707099 for `e58e591a` (U3.04) is `queued` since 2026-12-11 10:33 UTC; the two before it (48509843801, 48232500904) ended `cancelled`. No run for `ff8a1d70`.
  - Windows: no Windows Rust result for `ff8a1d70`. Via `powershell.exe` from WSL (Windows NT 10.0.26300.0): `Get-Command pwsh` returns nothing; `Get-Command cargo` returns `C:\Users\dipen\.cargo\bin\cargo.exe` (a rustup shim, new since U3.09's `evidence/xos-win/windows.log` "cargo: not found"), but `cargo --version` started a download of the pinned `1.100.0-x86_64-pc-windows-msvc` toolchain ("info: syncing channel updates ... downloading 6 components"); I stopped it after 120 s (`taskkill /PID 30896`), so no Windows toolchain is installed. `04-lld/03-w3.md` §1 item 3 lets WSL2 count as the Windows host for evidence logs only; this record does not use it for item 2, and the WSL run above is the Linux leg. `evidence/xos-win/summary.json` (U3.09): `"pass": false`, Windows `tests_run: 0` (D-500, D-510, D-511).
  - Hidden-gate: `factory/bin/hidden-gate` and `factory/hidden-gate.md` exist at `ff8a1d70` (CR-096; `git diff --name-only 8366a31b ff8a1d70 -- factory/ .github/` is empty). `grep -n -i hidden .github/workflows/*.yml factory/checks.sh` -> no match: no workflow (`ci-win-selfhosted.yml`, `ci.yml`, `factory-checks.yml`, `ui-fidelity.yml`) runs it and `factory/checks.sh` does not call it. It runs only by hand on the PC (`factory/bin/hidden-gate <worktree> <job-id>`, `factory/hidden-gate.md` "Run by hand"). ADR-009 (`decisions/ADR-009-claude-factory.md` line 11): "Only CI job `hidden-gate` may read it"; this builder does not run it and reads no holdout content. Two results on `main` commits are recorded. The U3.04-U3.07 sweep input is a local run at `427c4c87` (the U2.00 merge, not `8366a31b`): `evidence/U3.07/summary.json` lines 13-16 `"summary_tests": 2678`, `"summary_tests_fail": 2634`, `"summary_tests_pass": 44`, `"ci_run": "local hidden-gate main-427c4c87.txt"` (same counts in `evidence/U3.04/summary.json` lines 12-16). A later operator run on `e58e591a` (U3.04's merge, 2026-12-12 02:14 IST) is summarised in `evidence/U3.22/gate-record.md` line 35 `hidden-gate: FAIL (2648 failed of 2678)` and line 37 `all result lines: PASS 30, FAIL 2648`. Neither is green, and no result exists for `ff8a1d70`.
  - `tools/test-all.sh` and `tools/test-all.ps1` exist at `ff8a1d70` (`ls tools/test-all.*`; CR-097). Not run here: both include the `holdout` step (`factory/bin/hidden-gate`, `tools/test-all.sh` line 15), which a builder may not run (ADR-009); `test-all.ps1` also needs `pwsh` and a Windows toolchain, absent above. U3.08 ran `test-all.sh` for its evidence: `evidence/xos-linux/summary.json` `"pass": false`, `tests_failed: 31`, `wall_s: 7222` (D-503 to D-508).
  - missing: a `checks.sh` result that is green regardless of host load: it is red at load ~20 (D-508 in `tests/e2e/cr_101_bind_compose/check.rs`; `codex_cold_start_misses_cap_warm_helper_fits`). owner: D-508 (`owner_module: M36`) via a fix unit (item 1); the codex test's owner (M29, `toolaah-ai-adapter`) for its wall-clock bound.
  - missing: Linux and Windows CI green on `main`. owner: operator (GitHub billing / spending limit, or a Dipen-via-Hanuman spend decision per ADR-023), then U2.20 (#159) for the self-hosted `win-pc` runner.
  - missing: Windows Rust result (native toolchain + `pwsh`). owner: operator (D-500, D-510), then U3.09 for `evidence/xos-win/`.
  - missing: hidden-gate green on `main`. owner: operator (wire `factory/bin/hidden-gate` into `factory/checks.sh` or a workflow; `factory/**` is protected), then `hidden-gate` as a required check per `build-start/NOTES.md`; the sweeps U3.04-U3.07 filed the failing FRs as the open defects of item 1.
  - missing: a green `tools/test-all.sh` run. owner: U3.08 (D-503 to D-508 owners).
- [x] `check_owned_paths.py` PASS; no open send-backs.
  - `python3 build-start/check_owned_paths.py` at `ff8a1d70` (head `c472797e`; Linux, Python 3.12.3), exit 0:
    ```
    issues=176 per_wave={0: 12, 1: 111, 2: 24, 3: 29} globs=598 crates=30 seeds=22 declared_handovers=5
    PASS
    ```
  - Windows, `powershell.exe` from WSL, `Set-Location \\wsl.localhost\Ubuntu\home\dipen\toolaah-wt\360-u3-00-w3-integrator; python3 build-start\check_owned_paths.py` (Python 3.15.2): same two lines, `PASS`, `$LASTEXITCODE` 0.
  - Send-backs: `gh pr list --state open --label factory:needs-info` -> `[]`.
  - Per-unit owned-path check (`git diff --name-only <base sha> <merge commit>` for each queue row, matched to the unit's meta-block `owned_paths`): 34 merges checked (queue rows 1-32, U4.01 #773, U4.01a / CR-077 #656). 29 changed only their own paths. Five did not, none with a CR or `takes_over`; U4.01a is listed after them because it falls outside U4.01's paths but inside its own:
    - U3.31 (#602): all 21 files outside its meta paths (`tests/e2e/pending_delivery.rs`, `tests/perf/...`): `crates/toolaah-read/tests/pending_delivery_g7/**` (11), `tests/e2e/pending_delivery/{mod,tests}.rs`, `evidence/U3.31/**` (8). The paths were set by the intake ACCEPT on #405 (2026-12-03 13:26 UTC, "Build, inside `owned_paths` only: 1. `crates/toolaah-read/tests/pending_delivery_g7/` ... 2. `tests/e2e/pending_delivery/`"); the meta block was not updated. No other issue owns them (`grep` of `build-start/issues/*.md`).
    - U3.03 (#754): `crates/toolaah-core-bin/src/lib.rs` (+6 lines in `mod scaffold`, skipping `tests/e2e/ui`); file owned by U0.9 / U2.01 (`04-lld/02-shared-files.md` lines 10, 17). Commit `97081390` and `evidence/U3.03/defects.md` (a) cite "Lakshmana ruling 11-12".
    - U3.02a (#755): `tests/e2e/Cargo.toml` (comment line only; owned by U0.9, `build-start/issues/U0.9-scaffold.md` line 75) and `tests/e2e/latency/mod.rs` (no owner).
    - U3.02b (#756): `tests/e2e/latency/mod.rs` (+5 lines; no owner).
    - U3.02c (#358): `tests/e2e/latency_ui.rs` (new, no owner).
    - U4.01a / CR-077 (#656), checked against U4.01's paths: `evidence/U4.01a/**` (4 files); inside CR-077's own `owned_paths` (`evidence/U4.01a/**`, #650 body), so not a breach.
  - Not blocking item 3 (`check_owned_paths.py` checks the issue registry, and no open send-back exists); recorded for the merger. owner of a ruling on the five unit exceptions: Lakshmana (technical).
- [ ] Indrajit benches for the wave signed (00-bench-hooks; W1 per-module budgets, W2 alloc 100-bar + RSS < 1 GB, W3 G7 C1-C5).
  - C1 upload, U3.11 (`ops/bench/c1/`, `evidence/g7-c1/`): runner merged; `evidence/g7-c1/notes.md` line 1 "G7 C1 live run is an operator follow-up", line 5 "`summary.json` here comes from a fakes run"; `evidence/g7-c1/summary.json` line 6 `"pass": false` (config 1 n=20, `indicative: true`). missing: live C1 run, both configs.
  - C2 n >= 1,000, U3.12a-d (`evidence/g7-c2a`-`g7-c2d`): every `summary.json` line 5 `"pass": false`. `evidence/g7-c2a/linux.log` line 85 failures "stack not up: GET http://127.0.0.1:8080/v1/readyz gave 000, not 200", "driver missing: code (owner U3.02a)"; `evidence/g7-c2b/linux.log` line 32 "mode dry, pass false"; `evidence/g7-c2c/linux.log` line 26 and `evidence/g7-c2d/linux.log` line 28 "NOT RUN: driver not found: .../tests/e2e/latency/ai/run-local.sh (U3.02b local path driver)". missing: all four C2 runs (n = 0).
  - C3 burst, U3.13 (`evidence/g7-c3/`): `notes.md` line 1 "the live C3 run is an operator follow-up", line 5 "from a fakes run (`"source": "fakes"`, `"pass": false`)"; `summary.json` line 6 `"pass": false`. missing: live C3 run, both configs.
  - C4 AI burst, U3.14 (`evidence/g7-c4/`): `notes.md` line 1 "live C4 run is an operator follow-up", line 5 "`summary.json` comes from the default (fakes) run"; `summary.json` line 6 `"pass": false`. missing: live C4 run.
  - C5 hooks, U3.15 (`evidence/g7-c5/`): `summary.json` live run, line 5 `"pass": false`: H-WSL PASS; H-CLI "NOT-RUN paid provider calls not enabled (--allow-paid)"; H-QWEN "NOT-RUN missing config: qwen_url"; H-TS "NOT-RUN ... windows NOT-RUN: missing config: pg_dsn"; H-FSYNC "NOT-RUN missing config: fsync_dsn" (`notes.md` lines 9-15). missing: H-CLI, H-QWEN, H-TS, H-FSYNC.
  - Sign-off: `grep -rn -i indrajit --include=*.md .` -> 197 hits; none is a W3 bench sign-off. Under `evidence/`, `ops/bench/`, `defects/` and `waves/` the only W3 hit is `evidence/U3.23/defects.md` line 3 ("Block D-61x is accepted pending the Indrajit G4-delta review"); the rest are design-review credits in `gates.md`, `04-lld/`, `decisions/`, issue texts and the W0-W2 close records.
  - `gates.md` line 15 as it reads now: `| G7 | Audit + perf sign-off | 08-audit/report-<ver>.md | Agastya + Indrajit | Indrajit | BLOCKED | | | |  |`.
  - missing: live G7 C1-C5 runs on the PC stack with a VPS standby. owner: operator (each unit's notes name the run as an operator follow-up), with U3.02a / U3.02b for the C2 drivers (D-590, D-594) and CR-119 to CR-122 for the stack (D-602 to D-604; CR-118 merged as PR #780 and fixes D-601 steps 1-2 only, `evidence/CR-118/defects.md`).
  - missing: Indrajit sign-off of G7 C1-C5. owner: Indrajit.
- [ ] Evidence dirs present (`evidence/<id>/linux.log`, `windows.log`, `summary.json`).
  - Per merged unit at `ff8a1d70` (PR #780 added only `evidence/CR-118/**`; dir = `evidence/<id>/`, or the evidence dir the unit's `owned_paths` names; "digests" = `summary.json` `image_digests`):

    | unit | evidence dir | linux.log | windows.log | summary.json | digests |
    |---|---|---|---|---|---|
    | U3.01 | `evidence/U3.01/` | absent | absent | absent | - |
    | U3.02a | `evidence/U3.02a/` | absent | absent | absent | - |
    | U3.02b | `evidence/U3.02b/` (dir absent) | absent | absent | absent | - |
    | U3.02c | `evidence/U3.02c/` (dir absent) | absent | absent | absent | - |
    | U3.03 | `evidence/U3.03/` | absent | absent | absent | - |
    | U3.04 | `evidence/U3.04/` | present | present | present | `[]` |
    | U3.05 | `evidence/U3.05/` | present | present | present | `[]` |
    | U3.06 | `evidence/U3.06/` | present | present | present | `[]` |
    | U3.07 | `evidence/U3.07/` | present | present | present | `[]` |
    | U3.08 | `evidence/xos-linux/` | present | present | present | 3 base-image digests (distroless, node, rust); no `toolaah-*` image |
    | U3.09 | `evidence/xos-win/` | present | present | present | `[]` |
    | U3.10 | `evidence/drill-promote/` | present | present | present | `[]` |
    | U3.11 | `evidence/g7-c1/` | present | present | present | fixture `sha256:aaaa…` (fakes run), not real |
    | U3.12a | `evidence/g7-c2a/` | present | present | present | `[]` |
    | U3.12b | `evidence/g7-c2b/` | present | present | present | `[]` |
    | U3.12c | `evidence/g7-c2c/` | present | present | present | `[]` |
    | U3.12d | `evidence/g7-c2d/` | present | present | present | `[]` |
    | U3.13 | `evidence/g7-c3/` | present | present | present | all-zero placeholder `toolaah-core:test@sha256:0000…`, not real |
    | U3.14 | `evidence/g7-c4/` | present | present | present | `[]` |
    | U3.15 | `evidence/g7-c5/` | present | present | present | `[]` |
    | U3.21 | `evidence/restore-drill/` | present | present | present | `[]` |
    | U3.22 | `evidence/U3.22/` | present | present | present | `[]` |
    | U3.23 | `evidence/U3.23/` | present | present | absent | - |
    | U3.24 | `evidence/U3.24/` | present | present | absent | - |
    | U3.25 | `evidence/U3.25/` | present | present | absent | - |
    | U3.26 | `evidence/U3.26/` | present | present | absent | - |
    | U3.27 | `evidence/U3.27/` (dir absent) | absent | absent | absent | - |
    | U3.28 | `evidence/U3.28/` | present | present | absent | - |
    | U3.29 | `evidence/U3.29/` | present | present | absent | - |
    | U3.30 | `evidence/U3.30/` | present | present | absent | - |
    | U3.31 | `evidence/U3.31/` | present | present | absent | - |
    | U3.32 | `evidence/U3.32/` | present | present | absent | - |

    Commands: `ls evidence/<dir>`; `python3 -c 'json.load(...)["image_digests"]'` per `summary.json`. No `summary.json` holds a real digest of a `toolaah-*` image (`release/rc-digests.md`). U3.10, U3.11 and U3.13-U3.15 use the dir their `owned_paths` give (`evidence/drill-promote/**`, `evidence/g7-c<n>/**`, ...), so `evidence/U3.10/` etc. do not exist by design.
  - Every present `summary.json` except U3.04-U3.07 says `"pass": false`.
  - Drills: U3.10 promote drill, `evidence/drill-promote/summary.json` line 5 `"pass": false`, every `numbers` value `null` (`rto_total_s`, `acked_txns_lost`, ...); `evidence/drill-promote/linux.log` line 139 "expected: blocked route, pass false ... (defects/D-520.md, D-521.md)" (VPS unreachable; placeholder digests). U3.21 restore drill, `evidence/restore-drill/summary.json` line 5 `"pass": false`, `latest.total_s` and `pitr.total_s` `null`, `drill_exit: 10`; `evidence/restore-drill/linux.log` line 28096 "expected: blocked route: summary.json has pass false and null numbers (D-580, D-581, D-582)". Neither drill has run.
  - missing: `linux.log`, `windows.log`, `summary.json` for U3.01, U3.02a, U3.02b, U3.02c, U3.03 (holdout-lane units; run evidence deferred to the PC-stack run by Lakshmana ruling 11-12, `evidence/U3.01/defects.md` (a), D-590, D-594) and U3.27 (no dir). owner: each unit (`evidence/<task>/` = that task, `04-lld/02-shared-files.md` line 26), run by the operator.
  - missing: `summary.json` for U3.23, U3.24, U3.25, U3.26, U3.28, U3.29, U3.30, U3.31, U3.32. owner: each unit for its own dir.
  - missing: real image digests in any `summary.json` (`04-lld/03-w3.md` §1 item 3). owner: U3.08 / U3.09 after images are built (see `release/rc-digests.md`).
  - missing: a run of the U3.10 promote drill and the U3.21 restore drill. owner: operator (VPS reachable, D-520, D-581; pgBackRest config, D-582), then U3.10 / U3.21.
- [x] Worktrees of merged issues removed (`git -C C:\toolaah worktree remove C:\toolaah-wt\<id>`).
  - `git worktree list` (2026-12-12 09:50 IST): 37 entries. `git worktree list | grep -E -- '-u3-|-u4-'` -> `/home/dipen/toolaah-wt/360-u3-00-w3-integrator c472797e [factory/360-u3-00-w3-integrator]` (this job) only. No merged W3 unit job has a registered worktree, and `ls /mnt/c/toolaah-wt/ /home/dipen/toolaah-wt/ | grep -- -u3-` shows no other `*-u3-*` dir.
- [ ] Then raise concurrency in `factory/config.json`: W0 3 -> W1 10 (25 after first 10 green) -> W2 25 -> W3 50 (cap = worktree count). Never raise mid-wave on red.
  - missing: wave not closed. `factory/config.json` at `ff8a1d70` line 2: `"concurrency": 100,`, already above the W3 step (50). This PR does not change it (`git diff origin/main...HEAD -- factory/config.json` is empty). owner: merger/operator.
- [ ] Integrator PR (U<n>.0 / U<n>.00) merged; next wave may start.
  - missing: this PR is the U3.00 integrator PR and has not merged. owner: merger.

## W2 blockers re-checked (`waves/W2/close.md` `## Status`, at `ff8a1d70`)

- 27 open `wave:2` issues: now 28 open (`gh issue list --label wave:2 --state open`: `161 455-460 539 576 603-608 692 694 703 704 720-726 730 731`). #139 (U2.00) closed with PR #752 merged (`427c4c87`); #690 (CR-098) closed with PR #753 merged (`63199774`). The other 26 from the W2 list are still open. Still a blocker; owner unchanged (each issue).
- `evidence/U2.00q/remaining.md` open rows: no commit touched `evidence/U2.00q/` since `88bcb7bf` (`git log 88bcb7bf..ff8a1d70 -- evidence/U2.00q/` -> empty). Still open; owner unchanged.
- `main` not green in CI (billing): still found, item 2 (runs 48923760697, 48923760712 on `ff8a1d70`). owner: operator.
- No Windows Rust result: still found, item 2 (a rustup shim is now on the Windows PATH, but no toolchain). owner: operator / U2.20.
- No hidden-gate run on `main`, not wired into `factory/checks.sh` or a workflow: still found, item 2; two local runs on `main` commits are recorded (44 / 2678 pass at `427c4c87`, 30 / 2678 at `e58e591a`). owner: operator.
- No Indrajit sign-off of the W2 benches; no live RSS / NFR-2 run (#731 open); no G-VPS evidence (#539 open, `evidence/U2.15/gvps.json` absent): all still found. owner: Indrajit, #731, #539.
- Evidence gaps U2.13, U2.53, U2.22: still found (`evidence/U2.13/` has `linux-U2.13.log`, `windows-U2.13.log`; `evidence/U2.53/` has `linux-test.log`, `windows-test.log`; `evidence/U2.22/` absent). owner: each unit.
- W2 exit criteria (live `compose up`, WA+UI e2e, NFR-2, RSS): not met at `ff8a1d70`; U3.22's ATs are `#[ignore]`d because the stack does not serve them (`evidence/U3.22/summary.json` `live_ats_run: 0`; D-600 to D-604). owner: CR-119 to CR-122 (CR-118 merged, D-601 steps 1-2 only), then U2.14 / #731.
- Concurrency `100` before close: still found, item 7.
- W2 integrator PR not merged: resolved, PR #752 merged 2026-12-11 00:44 +0530 (`427c4c87`).

## W3 exit criteria

Sources: `03-hld-waves.md` line 29 (W3 exit: "G7 evidence set (factory-pack)"),
line 44 (§4 item 4: "Release candidate = first green W3 run on Linux + Windows;
image digests published (NFR-20)"), `04-lld/03-w3.md` line 8 (§1 item 4) and
the §3 "gate / numbers" column.

- [ ] G7 evidence set (`03-hld-waves.md` line 29).
  - missing: live C1-C5 runs, drill runs and run evidence for U3.01-U3.03 (items 4, 5); `gates.md` line 15 G7 `BLOCKED`. owner: operator, then Indrajit + Agastya (G7 approvers, `gates.md` line 15).
- [ ] Release candidate: first green W3 run on Linux + Windows, image digests published (`03-hld-waves.md` line 44; `04-lld/03-w3.md` line 8).
  - `release/rc-digests.md` is headed `NOT A RELEASE CANDIDATE`: no green Linux or Windows run (item 2) and all six `deploy/compose.yaml` images are `@sha256:0000…` placeholders.
  - missing: as listed in `release/rc-digests.md`. owner: operator, U3.08, U3.09, U2.14 (compose digests via the merger).
- [ ] U3.01: all GC-01a..10 expected writes/asks/replies; 0 unexplained shadow diffs. missing: no replay run (`evidence/U3.01/defects.md` (a), "deferred to PC-stack run; owner: operator"). owner: operator, then U3.01.
- [ ] U3.02a-c: n >= 200 per path, p50/p95 within the `03-w3.md` §3 budgets. missing: no real-clock run (D-590, D-594; no `evidence/U3.02b/`, `evidence/U3.02c/`). owner: operator, then U3.02a/b/c.
- [ ] U3.03: save p95 240 ms / p99 300 ms, re-allot visible, SSE fallback. missing: no run evidence (`evidence/U3.03/` has only `defects.md`). owner: operator, then U3.03.
- [x] U3.04-07: every FR in range has >= 1 PASS or an open D-nnn. `evidence/U3.04/summary.json`, `U3.05`, `U3.06`, `U3.07` line 5 `"pass": true`; for example U3.04 `fr_live: 17`, `fr_pass: 0`, `defects_opened: 17`; U3.07 `pass: 3`, `defects: 51`. The criterion holds because the defects are open, not because the FRs pass.
- [ ] U3.08: Linux green; digests recorded. missing: `evidence/xos-linux/summary.json` line 9 `"pass": false`, `tests_failed: 31` (D-503 to D-508); digests are base images only. owner: U3.08 with the D-50x owners.
- [ ] U3.09: Windows green; same digests as U3.08. missing: `evidence/xos-win/summary.json` line 5 `"pass": false`, Windows `tests_run: 0`, `image_digests: []` (D-510, D-511). owner: operator, then U3.09.
- [ ] U3.10: RTO <= 30 min; 0 acked txns lost; fenced primary refuses writes until LSN check. missing: drill not run (item 5; D-520, D-521). owner: operator, then U3.10.
- [ ] U3.11: C1 config 1 save p99 <= 300 ms during upload; config 2 3001 block, recovery, 3006. missing: fakes run only (item 4). owner: operator, then U3.11.
- [ ] U3.12a-d: C2 n >= 1,000 per path. missing: n = 0 on every path (item 4; D-542 for U3.12b). owner: operator, U3.02a / U3.02b drivers, then U3.12a-d.
- [ ] U3.13: C3 save p99 <= 500 ms, re-allot p95 <= 1.5 s, BUSY only beyond 64. missing: fakes run only (item 4). owner: operator, then U3.13.
- [ ] U3.14: C4 permits 2/1, every reply < 60 s, holding at 45 s. missing: fakes run only (item 4). owner: operator, then U3.14.
- [ ] U3.15: each hook PASS or a D-nnn. missing: H-CLI, H-QWEN, H-TS, H-FSYNC `NOT-RUN` with no D-57x (item 4). owner: operator (paid-call approval for H-CLI: Dipen via Hanuman), then U3.15.
- [ ] U3.21: `ledger_head` hash and row counts match; 0 acked txns missing; <= RTO 30 min. missing: drill not run (item 5; D-580 to D-582). owner: operator, then U3.21.
- [ ] U3.16-20: regression test red before, green after; Linux + Windows CI. missing: slots closed `NOT_PLANNED`; 136 open defects have no fix unit (item 1). owner: Lakshmana.

## Status

W3 OPEN

Blockers:
- Open `wave:3` issues neither merged nor `factory:needs-human` with a decision: #776-#779 (CR-119 to CR-122), #538 (U4.02), #659 (rejected, still open); #164 and #166 merged but still open. owner: each CR job; Dipen via Hanuman for U4.02; merger to close #659, #164, #166.
- 136 open `defects/D-*.md`, no fix unit and no `D-*-fix.md`; slots U3.16-U3.20 closed. owner: Lakshmana (grouping / `wontfix`), then fix units.
- `main` not green: `bash factory/checks.sh` red under load (exit 101 at `8366a31b` on D-508 and at `ff8a1d70` on the codex timing test; one green run at `ff8a1d70` at load < 8); CI jobs not started on `ff8a1d70` (billing); no Windows Rust result; hidden-gate not wired, 44 / 2678 pass at `427c4c87` and 30 / 2678 at `e58e591a`; `tools/test-all.sh` red in U3.08's run. owner: operator, U2.20, U3.08, U3.09.
- G7 C1-C5: no live run (fakes or NOT RUN only); no Indrajit sign-off; `gates.md` G7 `BLOCKED`. owner: operator, U3.02a / U3.02b (drivers), Indrajit.
- Evidence: no logs or `summary.json` for U3.01, U3.02a-c, U3.03, U3.27; no `summary.json` for U3.23-U3.26, U3.28-U3.32; no real image digests; promote and restore drills not run. owner: each unit, operator.
- Not a release candidate (`release/rc-digests.md`): no green Linux + Windows run, all six compose images on the all-zero placeholder. owner: operator, U3.08, U3.09, U2.14 via the merger.
- W2 blockers still open (section above). owner: as listed there.
- Five merged units changed files outside their meta `owned_paths` without a CR or `takes_over` (U3.31, U3.03, U3.02a, U3.02b, U3.02c; item 3). owner: Lakshmana (ruling).
- Merge-order breach: U3.25 merged before U2.39-U2.45 (`waves/W3/queue.md` "Merge-order check"). Record only; owner: merger.
- Concurrency already `100` in `factory/config.json` before close; this PR does not change it. owner: merger/operator.
- This integrator PR not merged. owner: merger.

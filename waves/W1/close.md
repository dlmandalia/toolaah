# W1 wave close

U1.0 W1 integrator, 2026-12-04. Checklist from `.claude/agents/merger.md`
"Wave-close checklist" (lines 42-49), same order and wording. `[x]` = met,
with evidence. `[ ]` = not met, with `missing:` and `owner:`. `[N/A]` = does
not apply to W1, with reason and source.

All commands below ran on 2026-12-04 (02:10 to 02:45 UTC) against
`origin/main` = `b573609abc50c4e575b0da48a86bebeaf2fb4a52` (`b573609`, merge
of `factory/248-follow-up-re-land`, PR #426), in
`/home/dipen/toolaah-wt/249-u1-0-w1-integrator` (Windows path
`\\wsl.localhost\Ubuntu\home\dipen\toolaah-wt\249-u1-0-w1-integrator`). The
last W1 unit merge is `aeaf1f3` (U1.1, PR #259); `a83e0dd` (CR-038, #422),
`b48313a` (U2.58) and `b573609` (CR-034 follow-up, #426) came after it. Merge
order: `waves/W1/queue.md`. Change requests: `waves/W1/cr/INDEX.md`.

Issue test names, mapped to this checklist:
- `all_wave_issues_merged_green` -> item 1 (every wave issue merged or needs-human).
- `holdout_gate_green_on_main` -> item 2 (`main` green, full gate + hidden-gate).
- `check_owned_paths_PASS` -> item 3 (`check_owned_paths.py` PASS, no open send-backs).

## Checklist

- [ ] Every wave issue merged or `factory:needs-human` with the decision recorded (Dipen via Hanuman for money/tax/scope/go-live; Lakshmana rule for technical).
  - U1.1 to U1.109 merged: rows 1 to 109 of `waves/W1/queue.md` (first-parent merge commits on `origin/main`, last `aeaf1f3`). `gh issue list --label wave:1 --state open` -> only #13 (this issue); the other 114 `wave:1` issues are `CLOSED`.
  - U1.110 (issue #123, job `124-u1-110-m36-e2e`, `stage: rejected`, `pr: null`) did not merge and is not labelled `factory:needs-human`. `gh issue view 123`: `CLOSED`, reason `NOT_PLANNED`, labels `duplicate,wave:1`. Its comments carry factory intake REJECT (`tests/e2e/harness/**` is holdout-only) and "Lakshmana ruling 27-11 21:20: Close as duplicate. Fold this unit's scope into U2.22 (#161, replay harness) and U3.02a (#166 ...)".
  - `gh issue list --label factory:needs-human --state open`:
    ```
    [{"number":168,"title":"U3.02c latency UI save, re-allot, dashboard (P)"},{"number":161,"title":"U2.22 M36: golden WA set wired: replay harness (P)"}]
    ```
    Neither is a W1 issue. #161 (U2.22) is one of the two issues U1.110's scope was folded into.
  - missing: U1.110 is neither merged nor `factory:needs-human` with the decision recorded. A technical ruling exists on #123 (Lakshmana, closed as duplicate), but this record does not rule whether that closes item 1 or whether U1.110 is dropped from W1. owner: merger, with Lakshmana (technical) or Dipen via Hanuman (scope).
- [ ] `main` green: full gate + hidden-gate on the merge commit; Linux + Windows.
  - Linux: `bash factory/checks.sh` at `b573609` -> exit 0. `cargo check` finished in 1m 19s; `cargo test` finished in 3m 40s, 158 test-result lines, 657 passed, 0 failed, 10 ignored; then clippy, `toolaah-ui` `npm test` and `npm run build`. Tail:
    ```
    dist/index.html                  0.32 kB │ gzip:  0.23 kB
    dist/assets/index-D8gIruiX.js  222.60 kB │ gzip: 69.33 kB
    ✓ built in 1.03s
    toolaah checks passed
    ```
  - CI on push of `b573609` (`gh run list --commit b573609abc50c4e575b0da48a86bebeaf2fb4a52`): `factory-checks` run 47249411969 success; `ci` run 47249411951 failure: `rust (ubuntu-latest)` success, `rust (windows-latest)` failure.
  - Windows: native `cargo` is not installed on the Windows host (`Get-Command cargo` via `powershell.exe` from WSL returns nothing; Windows NT 10.0.26300.0), so the `rust (windows-latest)` CI leg is the Windows Rust result. It failed in `cargo test --workspace --locked`: `toolaah-e2e` `stack::tests::stack_errors_typed_zero_writes ... FAILED`, panicked at `tests\e2e\stack\tests.rs:180:5`, `test result: FAILED. 22 passed; 1 failed; 10 ignored`. The same test passes on Linux in the run above. `ci` on `main` also failed at the four commits before (`a83e0dd` run 47247318075, `aeaf1f3` 47247261782, `035c28a` 47245566367, `3e5bfec` 47216405906).
  - missing: Windows CI green on `main`. owner: U1.108 (owns `tests/e2e/stack`, `build-start/issues/U1.108-m36-stack.md`), via the merger's send-back.
  - missing: hidden-gate. `.github/workflows/` holds only `ci.yml`, `factory-checks.yml`, `ui-fidelity.yml`; no holdout run on `main` is wired in `factory/checks.sh` or the workflows either, so hidden-gate green on `main` cannot be shown. owner: U0.9 (workflow, per `build-start/NOTES.md`), then operator (required check, per `build-start/NOTES.md`).
  - missing: `tools/test-all.sh` and `tools/test-all.ps1`, named in issue #13 and in the merger's gate, do not exist (`tools/` holds only `codegen/` and `ui-fidelity/`). owner: Lakshmana (`tools/`, `04-lld/02-shared-files.md` section 1).
- [x] `check_owned_paths.py` PASS; no open send-backs.
  - `python3 build-start/check_owned_paths.py` at `b573609` (Linux), exit 0:
    ```
    issues=176 per_wave={0: 12, 1: 111, 2: 24, 3: 29} globs=598 crates=30 seeds=22 declared_handovers=5
    PASS
    ```
  - Windows, `powershell.exe` from WSL, `Set-Location \\wsl.localhost\Ubuntu\home\dipen\toolaah-wt\249-u1-0-w1-integrator; python3 build-start\check_owned_paths.py` (Python 3.15.2): same two lines, `PASS`, exit 0.
  - Send-backs: `gh pr list --state open --label factory:needs-info` -> `[]`.
- [ ] Indrajit benches for the wave signed (00-bench-hooks; W1 per-module budgets, W2 alloc 100-bar + RSS < 1 GB, W3 G7 C1-C5).
  - `04-lld/00-bench-hooks.md` (20 lines) names Indrajit only as a source (line 2: `indrajit-g4-lld-w0w1.md`, `indrajit-g4-lld.md`). It lists no W1 bench run and no sign-off: section 1 (line 5) gives the `bench_<module>_<op>` naming rule with examples, section 2 (lines 8-12) is the G7 method, section 3 (lines 15-20) the shadow/PC hooks.
  - `grep -rn -i indrajit --include=*.md .` finds no W1 bench sign-off anywhere in the repo. The hits are design-review credits: `gates.md` G4 LLD PASS entries (for example line 38, "G4 LLD W0+W1 PASS (Indrajit R2 ...)") and the G7 row (line 15, `BLOCKED`), LLD/HLD/ADR source lines, and the integrator issue texts. None signs a W1 bench run.
  - missing: Indrajit sign-off of the W1 per-module budget benches. owner: Indrajit (sign-off), each module unit for its `bench_<module>_<op>` runs.
- [ ] Evidence dirs present (`evidence/<id>/linux.log`, `windows.log`, `summary.json`).
  - Counted at `b573609` for U1.1 to U1.110: 109 dirs; 105 with `linux.log`; 105 with `windows.log`; 0 with `summary.json`.
  - missing: `linux.log` and `windows.log` in `evidence/U1.59` (has `linux-U1.59.log`, `windows-U1.59.log`), `evidence/U1.64` (has only `linux.txt`), `evidence/U1.87` (has `linux-*.log`, `windows-*.log`), `evidence/U1.92` (has `linux-*.log`, `windows-*.log`); `evidence/U1.110/` does not exist (unit not merged). owner: U1.59, U1.64, U1.87, U1.92, U1.110 (`evidence/<task>/` = that task, `04-lld/02-shared-files.md` section 1).
  - missing: no `evidence/U1.*/summary.json` exists (`ls evidence/*/summary.json` -> none). owner: each unit U1.1 to U1.110 for its own dir (`04-lld/02-shared-files.md` section 1).
- [x] Worktrees of merged issues removed (`git -C C:\toolaah worktree remove C:\toolaah-wt\<id>`).
  - `git worktree list` at `b573609`: 115 entries (80 under `/home/dipen/toolaah-wt/`, 34 under `/mnt/c/toolaah-wt/`, plus the main checkout). `git worktree list | grep -E 'toolaah-wt/[0-9]+-u1-'` -> only `/home/dipen/toolaah-wt/249-u1-0-w1-integrator` (this job). No W1 unit job has a registered worktree.
  - Not registered worktrees, left on disk: `/mnt/c/toolaah-wt/012-u1-1-m01-toolaah` and `/mnt/c/toolaah-wt/029-u1-18-m10-toolaah` are dangling symlinks to removed `/home/dipen/toolaah-wt/` dirs; `/mnt/c/toolaah-wt/045-u1-34-m16-toolaah/` holds only a `.git` file pointing at a `.git/worktrees/` entry that no longer exists. Cleanup is optional (operator).
- [ ] Then raise concurrency in `factory/config.json`: W0 3 -> W1 10 (25 after first 10 green) -> W2 25 -> W3 50 (cap = worktree count). Never raise mid-wave on red.
  - missing: wave not closed. `factory/config.json` at `b573609` already says `"concurrency": 100` (line 2; set by `c1b13ac` "factory: persist live concurrency cap and job queue ops tweaks", 2026-11-28, before the wave closed). This PR does not change it. owner: merger/operator.
- [ ] Integrator PR (U<n>.0 / U<n>.00) merged; next wave may start.
  - missing: this PR is the U1.0 integrator PR and has not merged. owner: merger.

## W1 exit criteria (`03-hld-waves.md` line 27)

- [ ] each PR: own files only.
  - `git diff --name-only <merge>^1 <merge>` for the 109 unit merges in `waves/W1/queue.md`, matched to each unit's `owned_paths`: 103 touch only their own paths. Six touch files outside them: U1.2 `a089bb3` (`crates/toolaah-ledger/Cargo.toml`), U1.32 `0e19ee2` (`Cargo.lock`, `crates/toolaah-render/Cargo.toml`), U1.48 `2ec040f` (`Cargo.lock`, `crates/toolaah-outbox/Cargo.toml`), U1.62 `7b4b74c` (`Cargo.lock`, `crates/toolaah-api/Cargo.toml`), U1.65 `85eaebf` (`contracts/sql/0100_read_views.sql`), U1.66 `228567b` (`contracts/sql/0105_v_trade_position.sql`).
  - missing: a recorded CR or handover for those six out-of-path edits (none is among the 5 declared handovers `check_owned_paths.py` counts). owner: merger (send-back or record), M00 owner for the manifest and `contracts/sql` files (`04-lld/02-shared-files.md` section 1).
- [ ] unit + contract tests.
  - Linux `cargo test` at `b573609`: 657 passed, 0 failed (item 2).
  - missing: a per-PR record that each unit shipped its unit and contract tests; this record does not audit them one by one. owner: merger (reviewer reports per PR).
- [ ] hidden-gate for its FRs.
  - missing: no hidden-gate workflow exists (item 2), so no per-PR holdout result is on record. owner: U0.9, then operator.
- [ ] Linux+Windows CI.
  - `ci` at `b573609`: `rust (ubuntu-latest)` success, `rust (windows-latest)` failure (item 2).
  - missing: Windows CI green on `main`. owner: U1.108.

## Status

W1 OPEN

Blockers:
- U1.110 (#123) neither merged nor `factory:needs-human`; Lakshmana closed it as a duplicate folded into U2.22/U3.02a, and whether that counts as the recorded decision (or U1.110 is dropped from W1) is not ruled here. owner: merger with Lakshmana / Dipen via Hanuman.
- `main` not green on Windows: `ci` run 47249411951 `rust (windows-latest)` fails `toolaah-e2e` `stack::tests::stack_errors_typed_zero_writes`. owner: U1.108.
- No hidden-gate workflow and `hidden-gate` not a required check. owner: U0.9, then operator.
- No `tools/test-all.sh` / `tools/test-all.ps1`. owner: Lakshmana.
- No Indrajit sign-off of W1 per-module benches. owner: Indrajit.
- Evidence: `linux.log`/`windows.log` missing for U1.59, U1.64, U1.87, U1.92, U1.110; `summary.json` missing for all units. owner: each unit.
- Six unit merges edited files outside their `owned_paths` with no recorded CR or handover (U1.2, U1.32, U1.48, U1.62, U1.65, U1.66). owner: merger, M00 owner.
- Concurrency already `100` in `factory/config.json` before close; this PR does not change it. owner: merger/operator.
- This integrator PR not merged. owner: merger.

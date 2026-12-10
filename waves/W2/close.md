# W2 wave close

U2.00 W2 integrator, 2026-12-11. Checklist from `.claude/agents/merger.md`
"Wave-close checklist" (lines 42-49), same order and wording. `[x]` = met,
with evidence. `[ ]` = not met, with `missing:` and `owner:`. `[N/A]` = does
not apply to W2, with reason and source.

All commands below ran on 2026-12-10/11 (23:20 to 01:30 IST) against
`origin/main` = `88bcb7bffb87220f0ae71198f828d057c3d0a2da` (`88bcb7bf`, merge
of `factory/352-cr-116-invoiceapi-impl`, PR #751), in
`/home/dipen/toolaah-wt/282-u2-00-w2-integrator` (Windows path
`\\wsl.localhost\Ubuntu\home\dipen\toolaah-wt\282-u2-00-w2-integrator`). The
last W2 unit merge is `034f3204` (U2.00q, PR #672, 2026-12-07 20:33); the CRs
after it are in `waves/W2/cr/INDEX.md`. Merge order: `waves/W2/queue.md`.

Issue test names, mapped to this checklist:
- `all_wave_issues_merged_green` -> item 1 (every wave issue merged or needs-human).
- `holdout_gate_green_on_main` -> item 2 (`main` green, full gate + hidden-gate).
- `check_owned_paths_PASS` -> item 3 (`check_owned_paths.py` PASS, no open send-backs).

## Checklist

- [ ] Every wave issue merged or `factory:needs-human` with the decision recorded (Dipen via Hanuman for money/tax/scope/go-live; Lakshmana rule for technical).
  - Merged: 78 W2 unit ids, rows 1-78 of `waves/W2/queue.md`; every one of their PRs is `MERGED` (`gh pr view`).
  - `gh issue list --label wave:2 --state open --limit 100` -> 30 issues (174 `wave:2` issues in all):
    ```
    731 730 726 725 724 723 722 721 720 704 703 694 692 690 608 607 606 605 604 603 576 539 460 459 458 457 456 455 161 139
    ```
    (#139 is this issue; titles and labels are in the per-issue lines below.)
  - Per open issue, other than #139:
    - #161 U2.22: merged under its own job (PR #312, `a6e7f547`, row 6). The open issue is stale: Lakshmana 2026-12-04 23:54 IST on #161, "job 145 already merged (PR #312) ... merger can close it". Counts as merged.
    - #576 U2.13a: `factory:needs-human` + `deferred`, decision recorded: "Parked post-go-live (Dipen t528u, 07-12 06:32 IST: \"Don't test qwen, we need to go live fast\"; ADR-025) ... Removed from the critical path" (comment 2026-12-07 01:11 UTC). Counts as needs-human with decision.
    - #539 U2.15v: label `deferred`, not `factory:needs-human`. Issue body: "Decider: Lakshmana for Dipen, 05-12 01:35 IST; Dipen 01:17 replaced the G-VPS pre-merge gate with G-PC ... Not blocking merge; recorded as a go-live risk (gates.md)." A recorded decision exists, but the issue is neither merged nor labelled `factory:needs-human`.
    - #455-#460 U2.07 defects 1-6 (`bug`, no comments): gaps. Owners per `evidence/U2.00q/remaining.md`: #455-#457 Recon/Asks/Sheet slots "U2.07 follow-ups, evidence/U2.07/defects.md 1-3 (#508 D2)"; #460 `Deps.settings` / `DepPorts` "owner: #460"; #458 routes and #459 vault fields have no named owner beyond U2.07 (#146, closed).
    - #603-#608 U2.53 defects 1-6 (`bug`, no comments): gaps. CR-116 (`evidence/CR-116/defects.md` (b)) closes the `InvoiceApi` half of D3 (#605) and D6 (#608) but leaves the issues open for the merger; the `EscalateApi` half of D3 stays open. Owner: U2.53 (#398, closed) via send-back.
    - #690 CR-098: job `356-cr-098-ci-runs` `stage: build`, `pr: null`; factory comment 2026-12-10 16:45 UTC "needs a human" (a new CI job breaks `scaffold::at_nfr_4_a`), label not set. Gap; owner: CR-098 job, decision Lakshmana (technical).
    - #692 CR-100: PR #732 merged (`8047828a`), library part only; merger comment 2026-12-09 "Item 2 (REST replay on routes, NFR-17) and item 3 are NOT delivered". Gap; owner: CR-100 follow-up.
    - #694 CR-102: PR #713 merged (`a99a1a77`), S-04 slice only; the rest is #720-#726. Gap; owner: #720-#726.
    - #720-#726 CR-102 follow-ups (S-05..S-12, ingest memory, xlsx cap), #730/#731 CR-099 follow-ups (native-Windows absent-key check, live `bench_rss`), #703/#704 CR-088 follow-ups: open, no job, not labelled. Gaps; owner: each issue.
  - `gh issue list --label factory:needs-human --state open`:
    ```
    654 CR-075 D-1: prototype lacks Receipts entry form (ui-fidelity decision)
    647 Follow-up CR-063 (c): stray untracked holdout test directory found in job worktree (ADR-009)
    576 U2.13a — live AC 4-7 re-run on a quiet host after CR-057/058/059
    ```
    Only #576 is a `wave:2` issue.
  - `evidence/U2.00q/remaining.md` (RULING-0720 item 1) at `88bcb7bf` still has open rows. Per the Lakshmana ruling of 09-12 (feedback on this job), each stays with its owner: Settings seed keys (M04 / M00, #508 D2) and the allotment amount placeholder (Dipen via Lakshmana, #667); EXTRA_BILLED leg (U2.61, #591); `VaultDelivery` mail transport (CR-071 follow-up, #616); `Ledger` / `DepPorts` (#460); Recon/Asks/Sheet, Read/Metrics, WaFlow/WaParse/Notify/AiAdapter, Ingest, Note/Settle slots, outbox payload contracts and the `digest`/`reminders`/`asset_gc` scheduler jobs (evidence/U2.07, U2.09, U2.08, U2.02, U2.28 and U2.00z defects, all #508 D2); `wa_outbox` / `bridge_auth` seams (evidence/U2.08/defects.md D7, #515); the ignored `wire_trades`, `wire_stock_alloc`, `wire_docs`, `wire_read`, `wire_wa`, `wire_admin` tests (contract CR, evidence/CR-110 defects 1-4, #616, #508 D2). Three rows are closed in code but not yet edited in the file: WA `Idem` over `msg_claim` (CR-114, PR #745; `evidence/CR-114/defects.md` "CR-114 closes it"), `InvoiceApi` + `/v1/invoices` (CR-116, PR #751; defects (b)) and the pool-class row, now partly open (CR-117, PR #744; defects D3 lists the slots still on `reads()`).
  - missing: 27 open `wave:2` issues (all above except #139, #161 and #576) are neither merged nor `factory:needs-human` with a recorded decision; the U2.00q open rows stay open. owner: each issue named above (send-back), with Lakshmana (technical) or Dipen via Hanuman (scope) for any that should be deferred past W2. `evidence/U2.00q/remaining.md` row edits for CR-114/116/117: owner U2.00q's file owner (`evidence/U2.00q/**`, #617), via the merger; this PR may not write `evidence/`.
- [ ] `main` green: full gate + hidden-gate on the merge commit; Linux + Windows.
  - Linux: `bash factory/checks.sh` at `88bcb7bf` -> exit 0. `cargo check` finished in 1m 23s; `cargo test --workspace --locked` finished in 24m 54s, 285 test-result lines, 2719 passed, 0 failed, 220 ignored; pg-tests ran ("pg-tests: PostgreSQL reachable"); then clippy, `toolaah-ui` `npm test` and `npm run build`. Tail:
    ```
    dist/index.html                  0.32 kB │ gzip:  0.23 kB
    dist/assets/index-D8gIruiX.js  222.60 kB │ gzip: 69.33 kB
    ✓ built in 951ms
    toolaah checks passed
    ```
  - W2 extra gate: `cargo nextest run -p toolaah-core-bin -p toolaah-api` (nextest 0.9.152 is installed, so nextest was run) at `88bcb7bf` -> exit 0, `Summary [  80.010s] 316 tests run: 316 passed (2 slow), 31 skipped`.
  - CI on push of `88bcb7bf` (`gh run list --commit 88bcb7bffb87220f0ae71198f828d057c3d0a2da`): `ci` run 48610125482 failure, `factory-checks` run 48610125384 failure. None of their jobs started: `rust (ubuntu-latest)`, `rust (windows-latest)` and `rust-pg (ubuntu-latest, postgres:16)` each carry the annotation "The job was not started because recent account payments have failed or your spending limit needs to be increased." Every `ci` / `factory-checks` run on `main` since at least 2026-12-08 (`3e4191f6`, run 48136419594) shows the same; the last `ci` success on `main` is run 46036454304 at `03e04de3` (2026-11-27).
  - `ci-win-selfhosted.yml`: run 48509843801 for `4d84795c` (CR-115) is `queued` since 2026-12-10 08:58 UTC, job `win-pc` never picked up; no run for `88bcb7bf`.
  - Windows: native `cargo` and `pwsh` are not installed on the Windows host (`Get-Command cargo` and `Get-Command pwsh` via `powershell.exe` from WSL return nothing; Windows NT 10.0.26300.0), and neither Windows CI leg ran, so there is no Windows Rust result for `88bcb7bf`.
  - missing: Linux and Windows CI green on `main`. owner: operator (GitHub billing / spending limit), then U2.20 (#159) for the self-hosted `win-pc` runner.
  - missing: hidden-gate result on `main`. CR-096 (PR #715) added `factory/bin/hidden-gate`, but no workflow in `.github/workflows/` (`ci-win-selfhosted.yml`, `ci.yml`, `factory-checks.yml`, `ui-fidelity.yml`) runs it and `factory/checks.sh` does not call it (`evidence/CR-096/defects.md` "Human-land": a. add the snippet to `factory/checks.sh`; b. write `hidden-gate.conf` and record one green run). owner: operator (human-land a/b, `factory/**` is protected), then `hidden-gate` as a required check per `build-start/NOTES.md`.
  - `tools/test-all.sh` and `tools/test-all.ps1` exist at `88bcb7bf` (CR-097, PR #728, `1b79480c`). They were not run here: `test-all.ps1` needs `pwsh` and Windows `cargo`, absent above.
- [x] `check_owned_paths.py` PASS; no open send-backs.
  - `python3 build-start/check_owned_paths.py` at `88bcb7bf` (Linux), exit 0:
    ```
    issues=176 per_wave={0: 12, 1: 111, 2: 24, 3: 29} globs=598 crates=30 seeds=22 declared_handovers=5
    PASS
    ```
  - Windows, `powershell.exe` from WSL, `Set-Location \\wsl.localhost\Ubuntu\home\dipen\toolaah-wt\282-u2-00-w2-integrator; python3 build-start\check_owned_paths.py` (Python 3.15.2): same two lines, `PASS`, exit 0.
  - Send-backs: `gh pr list --state open --label factory:needs-info` -> `[]`.
- [ ] Indrajit benches for the wave signed (00-bench-hooks; W1 per-module budgets, W2 alloc 100-bar + RSS < 1 GB, W3 G7 C1-C5).
  - U2.17 alloc 100-bar: `crates/toolaah-alloc-engine/benches/solve_100.rs`; `evidence/U2.17/linux.log` line 74 `GATE bench_alloc_engine_solve/100 n=1000 p50=3.717 p99=6.256 p999=8.634 peak_mb=9.96 allocs_per_iter=1 PASS`; `evidence/U2.17/windows.log` line 85 `GATE bench_alloc_engine_solve/100 ... p99=6.184 ... PASS`. Bench result exists.
  - RSS < 1 GB (U2.18): `bench_rss` (`ops/bench/common/run.sh`) ran only against a throwaway fake core (`evidence/U2.18/linux.log` lines 83-102, "gate RSS max: PASS (500.0 MiB ...)" from a stubbed `rss_bytes`). CR-099 (PR #727) now serves `/status rss_bytes`, but the live run is open as #731 ("live bench_rss run against core-bin /status rss_bytes").
  - G-VPS: `evidence/U2.15/gvps.json` does not exist at `88bcb7bf`; `evidence/U2.15/gpc.json` (G-PC, CR-052) does. #539 U2.15v (G-VPS probe) is open and `deferred`, "Not blocking merge; recorded as a go-live risk".
  - Sign-off: `grep -rn -i indrajit --include=*.md .` finds no W2 bench sign-off. `04-lld/00-bench-hooks.md` names Indrajit only as a source; the hits are design-review credits (`gates.md` line 42 "G4 W2+W3 = PASS (Indrajit final 08:01 ...)", line 49), the G7 row (`gates.md` line 15, `BLOCKED`) and issue texts.
  - missing: Indrajit sign-off of the W2 alloc 100-bar and RSS < 1 GB benches. owner: Indrajit.
  - missing: a live RSS < 1 GB run against core-bin. owner: #731 (CR-099 follow-up).
  - missing: G-VPS evidence. owner: #539 U2.15v (Dipen to provide VPS access; deferred by Lakshmana for Dipen).
- [ ] Evidence dirs present (`evidence/<id>/linux.log`, `windows.log`, `summary.json`).
  - Counted at `88bcb7bf` for the 78 merged W2 ids: 77 `evidence/U2.*` dirs; 75 with `linux.log`; 75 with `windows.log`; 1 with `summary.json` (`evidence/U2.01/summary.json`).
  - missing: `linux.log` and `windows.log` in `evidence/U2.13` (has `linux-U2.13.log`, `windows-U2.13.log`) and `evidence/U2.53` (has `linux-test.log`, `windows-test.log`); `evidence/U2.22/` does not exist (holdout lane, PR #312). owner: U2.13, U2.53, U2.22 (`evidence/<task>/` = that task, `04-lld/02-shared-files.md` section 1).
  - missing: `summary.json` in every W2 evidence dir except `U2.01`. owner: each unit for its own dir.
- [x] Worktrees of merged issues removed (`git -C C:\toolaah worktree remove C:\toolaah-wt\<id>`).
  - `git worktree list` at `88bcb7bf`: 57 entries (50 under `/home/dipen/toolaah-wt/`, 4 under `/mnt/c/toolaah-wt/`, plus the main checkout `/mnt/c/toolaah` and two holdout-local checkouts under `/home/dipen/ho296-*`). `git worktree list | grep -E 'toolaah-wt/[0-9]+-u2-'` -> `/home/dipen/toolaah-wt/282-u2-00-w2-integrator` (this job) and `/home/dipen/toolaah-wt/287-u2-13a-live-ac` (U2.13a, not merged, `stage: needs-human`). No merged W2 unit job has a registered worktree, and no `*-u2-*` dir is left under `/mnt/c/toolaah-wt/`.
- [ ] Then raise concurrency in `factory/config.json`: W0 3 -> W1 10 (25 after first 10 green) -> W2 25 -> W3 50 (cap = worktree count). Never raise mid-wave on red.
  - missing: wave not closed. `factory/config.json` on `origin/main` (`88bcb7bf`) says `"concurrency": 100` (line 2), already above the W3 step. This PR does not change it. owner: merger/operator.
- [ ] Integrator PR (U<n>.0 / U<n>.00) merged; next wave may start.
  - missing: this PR is the U2.00 integrator PR and has not merged. owner: merger.

## W2 exit criteria (03-hld-waves.md line 28)

- [ ] `compose up` healthy.
  - `evidence/U2.14/linux.log` and `windows.log` show only `docker compose ... config -q` and static checks (exit 0) plus `check_restart.ps1` PASS; `evidence/U2.14/defects.md`: "Live `up` (`compose_up_pc_smoke`) cannot pass until D1-D8 are fixed".
  - missing: a live `compose up` reaching healthy. owner: U1.100 / U1.101 / U1.103 for D1-D9 in `evidence/U2.14/defects.md` (each row names its owner), then U2.14 for the live smoke.
- [ ] e2e smoke booking WA+UI.
  - `tests/e2e/main.rs` `e2e_boot_flow` is green over HTTP on the full DB boot (`evidence/U2.00q/remaining.md`, "Tests" table), but `/wa/*` answers 401 with no `bridge_auth` and no UI leg is run.
  - missing: an e2e booking through WA and the UI. owner: #515 (`bridge_auth`), evidence/U2.08/defects.md (#508 D2) for the WA slots, then U3.22 (W3 e2e).
- [ ] NFR-2 300 ms.
  - `evidence/U2.18/linux.log` lines 99-100 (`ui_save p99: PASS (11.8 ms ...)`) are against a fake core; `evidence/U2.11/*.log` `AT-NFR-2-a` is a UI unit test.
  - missing: NFR-2 measured against the real core. owner: #731 (live `bench_rss`), sign-off Indrajit.
- [ ] RSS < 1 GB.
  - missing: live run (item 4). owner: #731, sign-off Indrajit.

## Post-go-live, not gating (RULING-0720 item 2)

FR-163 / v061 set #584-#596: all merged, none left open. CR-060 #584 (PR #600), CR-061 #585 (#601), CR-062 #586 (#640), CR-063 #587 (#644), CR-064 #588 (#610), CR-065 #589 (#609), CR-066 #590 (#621), U2.61 #591 (#633), U2.62 #592 (#634), U2.63 #593 (#637), U2.64 #594 (#638), U2.65 #595 (#651); #596 is U3.32 (wave 3, closed).

## Status

W2 OPEN

Blockers:
- 27 open `wave:2` issues neither merged nor `factory:needs-human` with a decision: #455-#460 (U2.07 defects), #603-#608 (U2.53 defects), #539 (U2.15v, deferred, not labelled), #690 (CR-098), #692 (CR-100), #694 (CR-102), #703, #704, #720-#726, #730, #731. owner: each issue; Lakshmana / Dipen via Hanuman to defer any past W2.
- `evidence/U2.00q/remaining.md` open rows, each with the owner named in item 1; rows closed by CR-114/116/117 not yet edited. owner: the named owners; file edits by the `evidence/U2.00q/**` owner via the merger.
- `main` not green in CI: no `ci` / `factory-checks` job starts (GitHub billing / spending limit); `ci-win-selfhosted` queued with no runner. owner: operator, then U2.20.
- No Windows Rust result for `88bcb7bf`. owner: operator (billing) / U2.20.
- No hidden-gate run on `main`; not wired into `factory/checks.sh` or a workflow. owner: operator, then required check.
- No Indrajit sign-off of the W2 benches; no live RSS / NFR-2 run (#731); no G-VPS evidence (#539). owner: Indrajit, #731, #539.
- Evidence: `linux.log`/`windows.log` missing for U2.13, U2.53, U2.22; `summary.json` missing for all units but U2.01. owner: each unit.
- W2 exit criteria not met: live `compose up` healthy, WA+UI e2e booking, NFR-2 and RSS on the real core. owner: as listed above.
- Concurrency already `100` in `factory/config.json` before close; this PR does not change it. owner: merger/operator.
- This integrator PR not merged. owner: merger.

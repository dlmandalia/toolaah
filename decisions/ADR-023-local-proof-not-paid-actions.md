# ADR-023: Local proof on the PR; paid Actions is a pre-go-live item
Status: accepted (Hanuman ruling (b) 28-11 00:44 IST, no spend; Dipen's standing rule routes money questions to Hanuman)
Date: 2026-11-28 (IST) · Stage: W0 close / factory ops · Product: toolaah · Decider: Hanuman (b)
## Context
ADR-009 asked for branch protection on `toolaah` `main` with required checks before auto-merge: `factory/checks.sh` (CI), `hidden-gate`, reviewer verdict, reviewer-ui, and CI build/tests on Linux+Windows. On 2026-11-28 the GitHub Actions jobs on this private repo stopped starting: "account payments have failed or your spending limit needs to be increased." Hanuman 00:44 IST chose (b) no spend. Meanwhile the factory kept merging: PRs #237, #233 and #243 merged at 00:26, 00:35 and 00:40 IST with Actions checks already FAILED (billing, jobs never started). #235 (00:19 IST) had earlier green Actions from before the outage. All four were merged by `dlmandalia` via the factory path: local `factory/bin/gate`, then `flock merge.lock` + `gh pr merge --merge`. Zero GitHub reviews. The branch-protection and rulesets APIs return HTTP 403 "Upgrade to GitHub Pro or make this repository public" — this plan cannot enable or edit classic required status checks on a private repo, and upgrading is spend.

## Options
- **A. Keep paid Actions as a required check, and pay / raise the spending limit.** Against: Hanuman (b) no spend.
- **B. Local proof is the merge bar until go-live. Do not spend on Actions. Windows CI is a pre-go-live item. Paid Actions may be re-enabled later.** For: matches what the factory already did for #237/#233/#243; no Pro upgrade; workflow files stay in the repo.
- C. Bypass with `gh pr merge --admin`. Against: the factory path does not use `--admin`; a one-off bypass is a different bar.

## Decision
**B.** For every PR, a PR comment records the local proof, per ADR-009's evidence bar: commit SHA; cargo test / clippy log (Linux); hidden tests (PASS or N/A with reason); reviewer verdict; reviewer-ui / UI check (PASS or N/A). The factory merge path stays as it is: local gate + serial `merge.lock` + `gh pr merge --merge` (no `--admin`). GitHub Actions workflow files stay in the repo and may go green again later; they are not a merge gate while unpaid. Windows CI is a **pre-go-live** item, not a W0/W1 merge blocker (the Windows host has no native cargo; WSL Linux is the build proof). If the GitHub plan later includes branch protection (Pro, or a public repo, without a new spend decision), required Actions checks may be re-enabled then. They cannot be added or removed via API on this plan today (403). Hidden-gate remains a holdout CI job in ADR-009; until Actions is paid or a local hidden-gate exists, record hidden tests in the PR comment (N/A when the unit has no holdout).

## Consequences
- Easier: W1 can merge on the same path that already landed #237/#233/#243; no billing change.
- Harder: G7 / Agastya must read the PR comment and local logs, not Actions; a missing or hand-edited log is still a FAIL (ADR-009). Windows evidence waits until pre-go-live (or a later Actions re-enable).
- Remaining: re-enable paid Actions only after a spend decision; then restore ADR-009 required checks if the plan allows branch protection.

## Evidence / links
- Hanuman 28-11 00:44 IST (b), no spend; Lakshmana 00:45 (merge path / watchdog / re-queue)
- PRs #235 (Actions green, merged 00:19:21 IST), #237/#233/#243 (Actions FAILED billing, still merged 00:26:25 / 00:35:52 / 00:40:44 IST) via `factory/bin/job merge` + `gh pr merge --merge`
- API 403 on `GET .../branches/main/protection` and `.../rulesets`; ADR-009 (amended 01:42), ADR-003, ADR-022

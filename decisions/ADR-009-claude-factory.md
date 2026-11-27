# ADR-009: Claude Code sessions build; our bots write docs and rules
Status: accepted (APPROVED)
Date: 2026-11-27 (IST) · Stage: G1 (process rule; ratify at G3) · Decider: Dipen 00:00 (factory split, via Hanuman); 00:03 picks 1A / launch phases / 3A; 00:04 auto-merge + Hanuman as CEO (Hanuman card); 00:29 Q11 B no own spend cap (plan limit only). Recorded by Lakshmana.
## Context
Our Grok bots wrote specs and also played dev/QA/audit. Dipen 00:00: bots only write docs and rules; Claude Code CLI (several sessions on his PC) does ALL build, test, review and UI-fidelity checking. Docs: https://code.claude.com/docs/en/sub-agents, /settings, /permissions, /memory.

## Decision
- **Four roles, each a separate Claude Code session** with its own instructions, skills and tool limits kept in the repo: `builder`, `holdout-writer` (hidden tests, before the builder), `reviewer` (run twice: spec mode, quality mode), `reviewer-ui` (UI issues).
- Role files live in the product repo (`.claude/agents/<role>.md`, per-role settings, skills, hooks). Layout and rules: `/workspace/kitchen/toolaah/factory-pack.md`.
- **Why separate sessions:** each starts with a fresh context (no shared chat). The builder never sees hidden tests (no way to code to the test). The reviewer never wrote the code. The reviewer-ui cannot loosen the fidelity config.
- **Hidden tests (1A, 00:03):** private GitHub repo `dlmandalia/toolaah-holdout`. Only CI job `hidden-gate` may read it (CI-only secret). Builder tokens and clones have no access.
- **Pack (3A, 00:03):** copy kitchen-native files from `/workspace/kitchen/_skills` into the product repo (skills, hooks, scripts, CI templates, gate-auditor). No plugin install.
- **Launch (00:03):** phase 1 = launcher scripts (`tools/factory/run-role.sh` / `run-role.ps1`) for the first ~5 issues. Phase 2 = unattended `claude -p` loop once proven; full-throttle is the goal. Proven criteria and loop guards are in factory-pack.md.
- **Handoff only through GitHub:** branches, PRs, and files in the repo (progress, evidence, reviews). No session reads another's transcript.
- **Merge (APPROVED, Dipen via Hanuman card 00:04 IST):** auto-merge when required checks pass (`hidden-gate`, Claude reviewer verdict, reviewer-ui verdict, CI build/tests on Linux+Windows); no human click. Dipen is asked only for money/tax rules, scope changes, and go-live.
- **Hanuman is CEO (APPROVED, same card 00:04 IST):** he runs the factory day to day. The 00:00 "manager only" line is superseded.
- Role instruction sources: kitchen-dev-loop, defect-to-check, ui-fidelity-gate, cross-os-evidence, fresh-context-review.
- **Bots still own:** docs (BRD, PRD, HLD, LLD, UX, test plan, audit report, release notes), rules and role instructions, gates.md, trace.csv, ADRs, tasks.md. Audits read evidence that Claude sessions produced; bots never run builds, tests or UI diffs.

## Consequences
- **G6 (UX):** Maya writes the prototype/spec; the `reviewer-ui` session runs the fidelity gate and leaves `fidelity-out/report.md`. Maya only judges Dipen-approved deviations.
- **Dev ↔ QA (between G6 and G7):** Shatrughna writes task specs and the builder/reviewer role text; Sushena writes 07-test-plan.md and the hidden-test specs. Claude sessions run them. Neither bot executes code.
- **G7:** Agastya becomes rule author and evidence reader: sets the checklist, reads CI results, reviewer files, cross-OS logs, fidelity report, model-check run, and writes 08-audit/report-<ver>.md from them. A missing or hand-edited log is a FAIL. Indrajit signs perf from numbers a Claude session measured.
- **G8:** Valmiki writes docs from evidence; Dipen's go-live stays (he is still asked for go-live).
- A bot that finds a code problem files a defect in `defects.md` (docs); a builder session fixes it. Bots do not patch code.
- Cost: more Claude sessions on Dipen's PC and subscription; usage is not measured yet. No own spend cap; Claude plan limit only (Dipen 00:25, confirmed 00:29 Q11 B).
- Risk: Claude session rules are partly advisory (`CLAUDE.md` is context, not enforcement); deny rules and hooks are the enforcement, CI is the gate (ADR-003 Enforcement over prose). Auto-merge makes a failed or skipped required check a hard block.
- Rejected: one all-in-one Claude session; bots running builds; hidden tests inside the builder's repo or only a local folder; installing kitchen-native as a plugin; a human click to merge routine PRs.


## Amended 2026-11-27 01:42 IST
Decider: Hanuman (CEO; Dipen delegated 01:35). Recorder: Lakshmana. Product name: **toolaah**. Repos: private `dlmandalia/toolaah` (local `C:\toolaah`) and `dlmandalia/toolaah-holdout`. Docker images `toolaah-*`; Compose project `toolaah`. Access: tailnet-only, no login. No env vars (ADR-008 / ADR-014).
- **Base:** copy [software-factory-claude-code-v2](https://github.com/zazencodes/zazencodes-season-3/tree/main/src/software-factory-claude-code-v2) (GPL-3.0, OK as internal dev tooling; no legal work). Skill `/factory run`, agents, `factory/bin/*`, dashboard. Spec-kit is optional (do not install unless asked). Kitchen skills from Nala's bbdms pack still apply (`kitchen-ui-fidelity-gate`, hidden tests, cross-OS).
- **holdout-writer** writes tests from the spec only into `dlmandalia/toolaah-holdout`, **before** the builder. The builder never reads that repo or test bodies.
- **Gate** checks out holdout with a deploy key (CI-only). The builder sees only a pass/fail summary (id, FR, PASS/FAIL, one-line message).
- **Protect** `tests/**` and `factory/**` in `dlmandalia/toolaah` (CODEOWNERS + `protected_paths`; override of upstream "don't protect tests").
- **reviewer-ui** is required on UI issues: run `/ui-fidelity` against `design/prototype` (BRD wins over the rough UI handoff). Model: Sonnet or stronger, not Haiku (override of upstream default).
- **Windows host = WSL2** (factory scripts are bash).
- **Branch protection** on `toolaah` `main` with required checks before auto-merge: `factory/checks.sh` (CI), `hidden-gate`, reviewer verdict, `reviewer-ui` (PASS or N/A).
- **Concurrency 3**, **max_rounds 3**, then label `factory:needs-human`. Kill switch: file `factory/stop` (a human creates or removes it). `/factory run` must check it before starting a job and after every check.
- Phase 1 still the first ~5 issues (drafts in `build-start/issues/`). Launch steps: `build-start/INSTALL-PROMPT.md` and `build-start/launcher-steps.md`.
## Evidence / links
- `/workspace/kitchen/toolaah/factory-pack.md`
- `/workspace/kitchen/_skills/README.md` (kitchen-native pack), `/workspace/kitchen/README.md` (Enforcement over prose)
- `build-start/` (INSTALL-PROMPT, checks.sh, launcher, first issues)
- https://github.com/zazencodes/zazencodes-season-3/tree/main/src/software-factory-claude-code-v2

## Amended 2026-11-27 07:05 IST
Decider: Dipen (via Hanuman). Recorder: Lakshmana. Factory base **confirmed**: [software-factory-claude-code-v2](https://github.com/zazencodes/zazencodes-season-3/tree/main/src/software-factory-claude-code-v2) (real layout: skill + 8 upstream agents, `factory/config.json`, `checks.sh`, `bin/{job,gate,route}`, `dashboard.html`). INSTALL HOLD lifted. 01:42 glue still stands (holdout-writer first; deploy-key hidden-gate; protect `tests/**` + `factory/**`; reviewer-ui Sonnet+ vs `design/prototype`; WSL2; branch protection + required checks before auto-merge; concurrency 3, max_rounds 3, then `factory:needs-human`, `factory/stop`). Wave 0 concurrency is 3. Nala owns repo creation. Kitchen/factory human escalation: **Dipen only, no deputy** (07:05 / 07:09). This is not a product-approver change; FR-5 stays any WA-group member.

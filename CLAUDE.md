<!-- factory-skills -->
## Software Factory skills (project skills in .claude/skills; list in SKILLS.md)
Claude sessions do ALL building, reviewing and checking. No bot runs these.
**Builder session**
- Use `test-driven-development`: failing test first, then code. Follow `kitchen-dev-loop` (one task at a time, max 5 fix rounds, then escalate to Dipen).
- Bugs: `systematic-debugging` (root cause before fix). Closing a defect: `kitchen-defect-to-check`.
- Before saying "done": `verification-before-completion` (run it, show output) + `kitchen-cross-os-evidence` (Linux + Windows).
- Pick a track with `kitchen-tracks-templates`. Track only goes up.
**Reviewer session (new session, fresh context, never the builder's chat)**
- Use `kitchen-fresh-context-review` + `receiving-code-review` rules; `kitchen-defect-to-check`; `kitchen-hidden-tests` (holdout tests the builder never sees; they live in the private repo `toolaah-holdout`, read by CI only, never in this repo - ADR-009); `kitchen-doc-drift`.
- Any UI PR: run `/ui-fidelity`. The HTML prototype (`design/prototype/screens`) is the source of truth. Built UI must match it exactly. No creative deviation. Never raise thresholds, add masks or drop states to pass.
- A deliberate deviation needs a dated Dipen-approved line in the PR: `UI-DEVIATION: <screen>/<breakpoint>/<state> — <what> — approved Dipen <YYYY-MM-DD> (<msg link>)`.
- Money, replication, locking or ledger designs: `kitchen-model-check`.
- Reviewer reports only; it does not fix. One consolidated report per round.
<!-- /factory-skills -->



## Concurrency ramp
`factory/config.json` `concurrency` starts at 3 (W0). Ramp (`toolaah.concurrency_ramp`): W0 3, W1 10 then 25, W2 25, W3 50. Only the merger raises it, after a clean wave close. Also never raise when WSL free RAM < 8 GB or the 1-min load > 14 (PC: 16 logical CPUs, 64 GB RAM). Drop one step on Claude rate-limit errors.

## Factory notes
- Stop: if `factory/stop` exists, start no job (human-only file).
- Worktrees: `C:\toolaah-wt\<id>` (WSL `/mnt/c/toolaah-wt/<id>`), never inside the repo.
- Review bots Greptile and Codex are advisory, not required checks.
- After U0.9 merges, add `hidden-gate` to required checks (see build-start/NOTES.md).

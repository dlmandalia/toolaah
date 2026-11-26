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



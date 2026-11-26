---
description: Run the UI fidelity gate against the HTML prototype and report PASS/FAIL.
---
Run the UI fidelity gate and report PASS or FAIL. Do not change the design to be "better" or more creative; the HTML prototype is the source of truth.

1. From the repo root, run:
   `node tools/ui-fidelity/fidelity.mjs tools/ui-fidelity/fidelity.config.json fidelity-out`
   If deps are missing: `cd tools/ui-fidelity && npm ci` (browsers come from the pinned Playwright container; on a raw host, `npx playwright install --with-deps chromium`).
2. Read `fidelity-out/report.md`.
3. Reply with `UI-FIDELITY: PASS|FAIL <n>/<m> cases`. On FAIL, list up to 10 defects as `case — check — prototype vs app`, and give the paths `fidelity-out/img/<case>.diff.png` (also `.prototype.png` and `.app.png`).
4. A failure is a fail unless the PR body has, for that case:
   `UI-DEVIATION: <screen>/<breakpoint>/<state> — <what> — approved Dipen <YYYY-MM-DD> (<msg link>)`
   After a valid approval, the prototype must be updated and the gate re-run to PASS.
5. Never raise thresholds, add masks, or drop states to force a pass.

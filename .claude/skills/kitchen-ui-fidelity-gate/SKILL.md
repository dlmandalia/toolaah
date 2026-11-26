---
name: kitchen-ui-fidelity-gate
description: >-
  Use when reviewing a PR that touches UI which has an HTML prototype:
  run the Playwright fidelity gate, read report.md, and give a hard PASS/FAIL.
  The prototype is the source of truth. Do not invent design changes.
---
# Kitchen UI fidelity gate

Owner: the Claude Code reviewer session on the PR. Builder sessions and Kitchen bots do not run this gate.

The HTML prototype is the source of truth. Set its path in `tools/ui-fidelity/fidelity.config.json` (`prototypeBase` + each screen's `prototype`). Typical values: `software-factory/screens/index.html` and `references/original-mockups`. The built UI must match it exactly. No creative deviation.

## Setup (once, in the build repo)
See `tools/ui-fidelity/INSTALL.md`. The files are already in the repo; pin Chromium via the Playwright container, and write `fidelity.config.json` from the example.

List every prototype screen and every state the prototype shows: default, hover, focus, empty, error, loading, disabled. Empty/error/loading need an app fixture hook (e.g. `window.__fixture()`). A missing prototype state is a gap: report it; do not invent the state.

Tokens: list key selectors (headings, body, buttons, inputs, cards, table cells, nav). The script reads computed colour, font, size, weight, line height, spacing, border, radius, shadow, size and position.

Mask only truly live regions (clock, live prices). Each mask needs a one-line reason in the config PR.

Licences (dev tools, used unmodified): Playwright Apache-2.0, pixelmatch ISC, pngjs MIT, axe-core MPL-2.0.

## Run
`node tools/ui-fidelity/fidelity.mjs tools/ui-fidelity/fidelity.config.json fidelity-out`

Use the same Linux container in CI and locally (see INSTALL.md). Pinned Chromium, DPR 1, reduced motion, animations off, caret hidden, fonts loaded, en-US, Asia/Kolkata. The prototype and the app must use the same font files.

Output: `fidelity-out/report.md` plus `img/<screen>__<breakpoint>__<state>.{prototype,app,diff}.png`. Red in the diff marks a changed pixel.

Exit: 0 = PASS, 1 = FAIL, 2 = setup error (also FAIL).

## Gate (hard rule)
PASS only if every screen × breakpoint × state meets all four checks:
- Same page size as the prototype.
- Pixel diff ratio ≤ 0.001 (0.1%). pixelmatch threshold 0.1, anti-aliasing ignored.
- 0 token mismatches (exact match, no tolerance).
- 0 axe-core violations of impact `serious` or `critical` in the built app.

Default breakpoints: 1440, 1280, 768 and 390 px wide. Add any breakpoint the prototype CSS defines.

Never raise thresholds, add masks, or drop states to make a run pass. That is itself a defect.

## Deliberate deviation
Allowed only when the PR body has this line for each case:
`UI-DEVIATION: <screen>/<breakpoint>/<state> — <what> — approved Dipen <YYYY-MM-DD> (<msg link>)`

Check the line against the report. After approval, update the prototype so it stays the truth, then re-run. The gate must end PASS with no standing exceptions.

## Review output
Verdict: `UI-FIDELITY: PASS|FAIL <n>/<m> cases`. On FAIL, list up to 10 defects as `case — check — prototype vs app`, plus the diff image paths. Report every failure in one batch.

Do not "fix" the design creatively. The only fix is to match the prototype, or a dated Dipen approval line as above.

## Why both pixel and token checks
Pixels catch layout and spacing drift. Tokens catch small colour or font drift that pixel thresholds miss. A one-channel colour change can be 0 different pixels and still fail the token check.

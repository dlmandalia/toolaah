# Factory skills installed in this repo (.claude/skills)
Installed 2026-11-27 by Nala on Dipen's OK (00:01 IST). Project level. Not committed.

| Skill | Source | Licence |
|---|---|---|
| kitchen-ui-fidelity-gate (+ `/ui-fidelity`, `tools/ui-fidelity`, `.github/workflows/ui-fidelity.yml`) | Software Kitchen (ours) | ours; uses Playwright Apache-2.0, pixelmatch ISC, pngjs MIT, axe-core MPL-2.0 (unmodified, dev only) |
| kitchen-dev-loop | Software Kitchen (ours, ported) | ours |
| kitchen-defect-to-check | Software Kitchen (ours, ported) | ours |
| kitchen-fresh-context-review | Software Kitchen (ours, ported) | ours |
| kitchen-tracks-templates | Software Kitchen (ours, ported) | ours |
| kitchen-cross-os-evidence | Software Kitchen (ours, ported) | ours |
| kitchen-doc-drift | Software Kitchen (ours, ported) | ours |
| kitchen-model-check | Software Kitchen (ours, ported) | ours |
| kitchen-hidden-tests | Software Kitchen (ours, new) | ours |
| test-driven-development | https://github.com/obra/superpowers @22f0b46 | MIT (LICENSE in folder) |
| systematic-debugging | https://github.com/obra/superpowers @22f0b46 | MIT |
| verification-before-completion | https://github.com/obra/superpowers @22f0b46 | MIT |
| requesting-code-review | https://github.com/obra/superpowers @22f0b46 | MIT |
| receiving-code-review | https://github.com/obra/superpowers @22f0b46 | MIT |
| webapp-testing | https://github.com/anthropics/skills @e4bb5d9 | Apache-2.0 (LICENSE.txt in folder) |

External skills are unmodified except `superpowers:` name prefixes removed. See SOURCE.txt in each folder.
Not installed: the kitchen-native 0.3.x pack (paused), other superpowers/anthropics skills (overlap or not needed).

## Software factory (zazencodes v2)
Added: `factory` (project skill, `.claude/skills/factory`). Agents in `.claude/agents`: intake, spec-writer, builder, reviewer-code, reviewer-security, reviewer-ux, reviewer-ui, approver, merger, holdout-writer.

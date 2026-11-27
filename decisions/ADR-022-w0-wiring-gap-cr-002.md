# ADR-022: W0 wiring gap: U0.0 scope missed workspace members; fixed by CR-002
Status: accepted (Lakshmana ruling 27-11 23:20 IST)
Date: 2026-11-28 (IST) · Stage: W0 close · Product: toolaah · Decider: Lakshmana
## Context
HLD `03-hld-modules` §2 says each module depends at compile time on `toolaah-ports` / `toolaah-types` only. Root `Cargo.toml` excluded `contracts/` "until U0.0 moves them into members", but U0.0 `owned_paths` was only `waves/W0/**`, so PR #229 wrote the wave-close record and left the crates out of the workspace. W1 specs told builders: if ports/types are unusable without a Cargo.toml edit, or if `toolaah-ui` / `toolaah-wa-bridge` `package.json` is missing, stop and send back to the merger. After #229 merged (22:16:42 IST 2026-11-27), 93 W1 jobs correctly wrote `STATUS: BLOCKED` and went `needs-human` (round 1, no PR). One shared wiring gap, not 93 business questions.

## Options
- **A. One M00 wiring CR (CR-002), then batch-feedback the 93.** Move `contracts/{ports,types,clock}` into workspace members, add the deps each crate manifest already expects, add compile-clean `toolaah-ui` and `toolaah-wa-bridge` skeletons (empty lib + README pointing at LLD owner units), and add `CODEOWNERS` per LLD. No business logic. For: one merge unblocks W1; matches HLD; no 93-way manifest drift.
- B. Leave each W1 builder to edit workspace manifests. Against: specs forbid it; would fork 93 Cargo.toml edits and break the serial merge lock.
- C. Re-open U0.0 and widen `owned_paths`. Against: #229 already merged; a follow-up CR is smaller and keeps U0.0's close record intact.

## Decision
**A.** CR-002 on `dlmandalia/toolaah` (issue and PR filed and merged under the serial `merge.lock`, auto-approve technical). Skeletons are Node/TS packages, not Rust crates, so `npm test` / `npm run build` go green (U0.9 ownership). Compile-time deps are ports+types only (plus `toolaah-ports` `features=["mock"]` dev-dep); W2 wiring deps stay out. `toolaah-clock` joins the workspace; clock remains the injectable time source (ADR-019). `factory/checks.sh` and dirty `factory/config.json` are not part of this CR. W0 is marked CLOSED in `waves/W0/close.md` with evidence for PRs #228, #229, and CR-002; residual operator items (hidden-gate, `contracts-v1` tag, `tools/test-all`, missing evidence dirs) stay listed and do not reopen the wave. After merge, `job feedback` returns the 93 `needs-human` jobs to `build` in batches that respect the live cap and load hysteresis (not all at once).

## Consequences
- W1 builders can use ports/types and the UI/WA package manifests without editing workspace files.
- Factory load: a mass re-queue can stampede `cargo` on `/mnt/c`; feedback is batched; per-worktree `CARGO_TARGET_DIR` on WSL ext4 is the cheap follow-up to cut NTFS D-state (not a shared target across worktrees; sccache optional).
- Residual W0 operator follow-ups remain owned as recorded in `close.md`.

## Evidence / links
- Lakshmana ruling 27-11 23:20 IST; U0.13 PR #228; U0.0 PR #229; CR-002 issue #245, PR #246 (open as of 00:25 IST 2026-11-28: GitHub Actions jobs did not start — account payments/spending limit). Linux proof 2026-11-28 00:04:45 IST on ext4 worktree: cargo check/test --workspace --locked, clippy -D warnings, npm test+build for toolaah-ui and toolaah-wa-bridge.
- `03-hld-modules` §2; `03-hld-waves` W0 exit; `04-lld/02-shared-files.md`; ADR-012, ADR-019

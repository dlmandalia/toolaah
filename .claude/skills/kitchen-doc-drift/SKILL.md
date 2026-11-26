---
name: kitchen-doc-drift
description: Use before review and before merge, when adding or moving a code folder, and when a README, requirement ID or doc path may be stale. Docs must match code; source wins.
---
# Docs vs code drift
- Every code folder has a `README.md` under 2 KB. Its first heading names the folder. It names every code file and subfolder, and nothing that is gone.
- Every FR/NFR ID in the PRD/spec appears in the trace list and is named in code or tests. No orphan IDs.
- Every `backticked` path in project docs exists.
- Source wins on conflict: fix the doc, or file a defect (kitchen-defect-to-check).
- Skip hidden, build, vendor, `node_modules` and symlinked folders.

## Quick check (PowerShell, from repo root)
List folders under `apps/` and `packages/` and compare with their README text; run `rg -n "\`[^\`]+/[^\`]+\`" **/*.md` and test each path with `Test-Path`. Report each mismatch with `fix:` saying what to do.

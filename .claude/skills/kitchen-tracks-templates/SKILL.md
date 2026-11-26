---
name: kitchen-tracks-templates
description: Use when opening work and picking a track (S/M/L), and when writing change.md, proposal.md, design.md or tasks.md. Sets track rules, tasks.md format and document size discipline.
---
# Tracks and task format
Pick the smallest track that fits. A track can only go UP. To go smaller, close the work and restart on the smaller track with a one-line reason.

- **S** (small, one change): one `change.md` (what, why, risk, verify). Gates: change, cross-OS evidence, review.
- **M** (feature): `proposal.md` (scope, Dipen OK), `design.md` (reviewed), `tasks.md`, then build, review, final.
- **L** (large / risky): M plus a deep design review and a model or load check where relevant.
Log `Track: S|M|L` and any `Risk:` / `UI:` tag at the top of the change or proposal. UI work adds the /ui-fidelity gate.

## tasks.md (lowercase file name)
```
- [ ] T012 [P1] [FR-4, NFR-2] one-line change
      Files: src/a.ts, `src/b c.ts`
      Verify: npm test -- a
```
- Same `[Pn]` = can run in parallel, so no two tasks in a group may write one file. A path ending in `/` owns everything under it.
- Files: relative paths, comma-separated; no globs, no absolute paths, no TBD.
- Every task has a Verify command that runs on Linux and Windows.

## Size discipline
Keep docs short: change.md one page; proposal/design a few pages; tasks one line each. If a doc keeps growing, split it or cut it. Hand sessions a fixed prompt with one path per line, not pasted content.

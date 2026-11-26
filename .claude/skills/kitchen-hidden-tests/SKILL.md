---
name: kitchen-hidden-tests
description: Use in the reviewer session to write holdout tests the builder never saw, keep them outside the builder's context, and run them at review. Catches code that only passes its own tests.
---
# Hidden (holdout) tests
The builder writes its tests (TDD). The reviewer writes a second set from the spec only, and the builder never sees them.

## Reviewer steps
1. Read the spec/requirement IDs and acceptance lines, NOT the builder's tests or code first.
2. Write 5-15 holdout tests: edge cases, boundaries, error paths, money/rounding, empty/null, permissions, idempotency. Name them `*.holdout.test.ts`.
3. Keep them out of the builder's reach (ADR-009): hidden tests live ONLY in a private repo (placeholder name `toolaah-holdout`) that only CI can read. Never put them in this repo, in `.claude/`, or anywhere the builder session can open. Push them to the private repo as `<task>/*.holdout.test.ts`.
4. CI checks out `toolaah-holdout` with a CI-only token and runs them against the PR branch (`npx vitest run <holdout files>`). Do not run them from the builder's working tree.
5. Report `HOLDOUT: PASS|FAIL <n>/<m>`. For each failure give the spec line, the input, expected, actual. Do not fix the code.
6. When a holdout test finds a real bug, give the builder the failing case as a normal finding (not the whole holdout file). Then add a permanent test to the repo (kitchen-defect-to-check).

## Rules
- Never ask the builder session to read the holdout repo. The builder only gets the failing case text, not the file.
- Tests assert the spec, not the current behaviour. Never weaken a holdout test to pass.
- Rotate: new holdout tests each review round.

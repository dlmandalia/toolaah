---
name: kitchen-defect-to-check
description: Use when closing any defect or review finding. Every fix ships a check (test or lint) that would have caught it, plus a cleanup of the same pattern elsewhere. The reviewer session enforces this at review.
---
# Defect to check
A defect is not closed until a check exists that would have failed before the fix.

## Log: `defects.md`
| ID | Status | Summary | Check | Cleanup |
|---|---|---|---|---|
| D-001 | closed | ... | tests/x.test.ts::test_y | rg "pattern": 2 copies fixed |

- Status: open, in-progress, wontfix, closed, fixed, done or resolved. Nothing else.
- Check: a file inside the repo (relative path, no absolute path, no `..`), optionally `::name`; the name must appear in that file.
- Cleanup: what you searched and changed, or "searched <query>: no other copies".

## Reviewer
Reject a close with no real check, a check that does not exist, or no cleanup line. A lint you add must say how to fix the root cause, not how to silence it.

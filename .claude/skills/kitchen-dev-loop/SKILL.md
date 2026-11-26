---
name: kitchen-dev-loop
description: Use for every build task from a task list or change note - before starting, after each fix round, and before saying the task is done. Test first, track progress, cap fix rounds, require review PASS and Linux + Windows evidence.
---
# Dev loop
Builder session works one task at a time. A separate reviewer session checks it (see kitchen-fresh-context-review).

## Rules
- Load only the task entry, its `Reads:` lines and the READMEs of folders you touch.
- Test first: write the failing test, see it fail, then write the code (use test-driven-development).
- Two checks by two different sessions: spec review (task + requirement IDs) and quality review.
- At 5 fix rounds, stop. Set `Status: escalated` and hand it to Dipen. Do not keep patching.
- Done = both reviews PASS + Linux and Windows evidence (kitchen-cross-os-evidence) + verification-before-completion.
- Fix all review findings of a round in one batch, not one at a time.

## Progress file `progress/<task>.md` (one line per key, updated in place)
```
Task: T012
Status: todo | in-progress | done | blocked | escalated
Fix rounds: 2
Spec review: PASS (<session>, <link>)
Quality review: PASS (<session>, <link>)
```
Invalid: over 5 fix rounds without `escalated`; `done` without two PASS reviews by different sessions; a key written twice.

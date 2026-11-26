---
name: kitchen-fresh-context-review
description: Use when reviewing a PR, design or any review round in the reviewer session. Review from a fresh context with only the diff, spec and task - no builder chat history. One consolidated report per round with severity tags.
---
# Fresh-context review
The reviewer runs in a NEW Claude session. It must not see the builder's chat, notes or reasoning. Inputs: the diff, the task entry, the spec/requirement IDs, the prototype (UI), the test results.

## Rules
- One consolidated report per round, all findings in one batch.
- A third round: stop and ask Dipen for a decide-and-move call.
- Full deep review (zoom out, comprehension, critique, implementation readiness) only for money, security, data-loss, replication or public-API changes. Others: critique + implementation readiness.
- Do not fix code in the review session. Report only.

## Report format
```
# Review: <PR or file> (<session>)
## Round 1
- [blocker] ...
- [major] ...
- [minor] ...
Overflow: up to 3 lines summarising findings beyond 20
```
Every finding starts with `[blocker]`, `[major]` or `[minor]`. Rounds are `## Round N`.
Verdict line last: `REVIEW: PASS` or `REVIEW: FAIL <n> blockers`.

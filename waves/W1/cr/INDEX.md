# W1 change requests (record)

U1.0 W1 integrator, 2026-12-04. This is a record only. It applies nothing:
no CR batch, no contract, manifest or code change. Each CR below was built
and merged by its own job; this file lists them.

A CR counts as W1 when it changed a W1 unit's files, whatever its merge date
(issue names such as `cr-031-m31-w1` tie them to the wave). Sources, read at
`origin/main` = `b573609abc50c4e575b0da48a86bebeaf2fb4a52` (`b573609`):

```
ls -d factory/jobs/*-cr-*            # main checkout; job.json fields issue, pr, stage
git log --merges --format='%h %p %ad %s' --date=iso origin/main | grep -iE 'cr-0|cr/|re-land'
gh pr view <n> --json state,mergeCommit,headRefName,mergedAt
git diff --name-only <merge>^1 <merge>   # files changed, matched to owned_paths in build-start/issues/*.md
```

Merge commit = the commit on `origin/main` that brought the CR's work in.
Where GitHub's `mergeCommit` differs from it, both are given.

| CR id | job | PR (or merge-train commit) | merge commit | W1 unit(s) changed | what changed |
|---|---|---|---|---|---|
| CR-033 | 233-cr-033-m31-w1 (issue #402) | #407 | `177426b` | U1.85 | `query_escalate` two-phase send hook (`ATTEMPTING` then `ACCEPTED`, never resends) in the bridge's `outbox_send`. |
| CR-034 | 237-cr-034-m18-w1 (issue #406) | #408 | `6844430` | U1.41 | `closed_short_stamp.rs` hook stamping `trade.closed_short_at` on the FR-56 short-close, called from `ExtraShort::extra_short`. |
| CR-031 | 225-cr-031-m31-w1 (issue #378) | #409 | `2f28856` | U1.85 | `booking_post` send hook (`booking_send_hook.ts`) with send-log replay in the bridge's `outbox_send`. |
| CR-035 | 239-cr-035-u1-41 (issue #411) | #423 (GitHub `mergeCommit` `5d955c8`) | `3ab638e` + `b8ae294` (first-parent commits, landed ahead of merge train `factory/merge-train-20261204-013006`) | U1.41 | FR-56 final short opens a carry/settle ask through a new `CarrySettleAskHook` seam instead of closing the trade. |
| CR-036 | 240-cr-036-u1-23 (issue #412) | #421 (merge-train `factory/merge-train-20261204-013006`) | `5d955c8` | U1.23 | `package_qty_stamp_hook` stamps nullable `package_qty` on new allocation rows at `CommitStore::save`. |
| CR-034 (settle) | 238-cr-034-m18-w1 (issue #410) | #424 (GitHub `mergeCommit` `23e99b2`) | `e2e18e2` (first-parent merge whose second parent is `23e99b2`) | U1.41 | Settle-only stamp hook in `closed_short_stamp.rs` (`closed_short_at`, `short_closed_qty`, `version`) per LLD `10-delta-v053-txn.md` §2 step 3. |
| CR-038 | 242-cr-038-u1-41 (issue #414) | #422 | `a83e0dd` | U1.41 | Reverts the #408 FR-56 auto short-close stamp call in `extra_short`; the hook stays with no caller. |
| CR-034 follow-up | 248-follow-up-re-land (issue #425) | #426 (merge-train `factory/merge-train-20261204-073805`) | `b573609` | U1.41 (tests and evidence only) | Re-lands the CR-034 test coverage that round 2 of #424 removed; no product code. |

Not merged:
- CR-032, job 232-cr-032-contracts-v1 (issue #401): `stage: rejected`, `pr: null`. Intake REJECT: the contracts-v1.4 files it lists are owned by U2.50 and land through that unit. Not W1 either (contracts for W2 unit U2.50).

Not W1 (left out of the table):
- CR-037, job 241-cr-037-u2-52 (issue #413), PR #427, merged as `b65f174` (first-parent): changes U2.52 only (`crates/toolaah-docs/src/invoice/`), a W2 unit.
- Shared-file CRs merged during W1 on `cr/*` branches with no factory job: #268 `a53c529` (CR-003 manifest gaps), #296 `95833fb` (M38 module ports), #299 `b8d7d6d` (tax mock dev-dep), #300 `92b1257` (per-job tmpdir), #302 `3eec8bb` (job holdout lane), #319 `3f9b7bc` (merge self-heal), #323 `abc9113` (CR-004 UI test scaffold), #324 `44402c3` (CR-005 settings deps), #351 `e31dc93` (ports runtime manifest dir), #355 `0785eff` (gate holdout e2e cargo), #353 `4ce82bb` (CR-006 wa-bridge test runner), `3a0e40d` (CR-007 outbox sqlx trybuild, merge train), `d804fef` (LLD confirm template, merge train), `2e1f65a` (CR-008 tx execute, merge train). Their files match only W0 owned paths (U0.7, U0.9, U0.10), `factory/**`, docs, or no unit's owned paths; none matches a W1 unit's `owned_paths`.

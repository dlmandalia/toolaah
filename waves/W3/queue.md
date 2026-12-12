# W3 merge queue (record)

U3.00 W3 integrator, 2026-12-12. 32 W3 unit ids reached `main`; 8 did not
(U3.02, U3.12, U3.16, U3.17, U3.18, U3.19, U3.20 and U3.00 itself). This file
records that history; it does not change it.

Source of every value:

```
gh issue list --label wave:3 --state all --limit 300 --json number,title,state,labels
gh issue view <n> --json body,state,stateReason,closedAt,comments   # meta blocks U3.22+, rejections
ls factory/jobs/*-u3-*/job.json                  # main checkout; fields issue, pr, stage (lead only)
gh pr view <n> --json state,mergeCommit,mergedAt,headRefName
git log --first-parent --merges --reverse --format='%h %p %ad %s' --date=format-local:'%Y-%m-%d %H:%M:%S' origin/main   # TZ=Asia/Kolkata
git log -1 --format=%P <merge commit>            # base sha = first parent
git merge-base --is-ancestor <sha> <first-parent commit>   # which first-parent commit carried an off-first-parent merge
git merge-base --is-ancestor <dependency merge> <unit merge>   # merge-order check below
```

run at `origin/main` = `ff8a1d705e6f18922b489e8f9715e0714d566bd3`
(`ff8a1d70`, merge of PR #780, CR-118, 2026-12-12 08:42 +0530). The last W3
unit merge is `8366a31b` (U3.12d, row 32); the only merge after it is PR #780
(CR-118, not a unit; `waves/W3/cr/INDEX.md`). A unit id is
every distinct `U3.<x>` title prefix among the 62 `wave:3` issues: U3.00-U3.32
plus U3.02a-c and U3.12a-d (40 ids). Each merged unit maps to its job in
`factory/jobs/<job>/job.json` (`stage: merged`, `pr`); every one of those PRs
is `MERGED` in `gh pr view`, and every merge commit is an ancestor of
`ff8a1d70`.

Columns:
- PR: the job's PR, confirmed with `gh pr view <n> --json
  state,mergeCommit,mergedAt,headRefName` (state `MERGED`). For merge-train
  rows the merge-train branch follows; the merge commit is the
  `Merge remote-tracking branch 'origin/factory/<job>' into
  factory/merge-train-<stamp>` commit that GitHub reports as `mergeCommit`.
- merge commit: GitHub's `mergeCommit` for the PR. "off first-parent; carried
  by `<sha>`": the merge commit is an ancestor of `origin/main` but not on its
  first-parent line; `<sha>` is the first first-parent commit that contains it
  (`890fd61c`, the same carrier `waves/W2/queue.md` names for rows 39-43).
- merge time: GitHub `mergedAt`, +0530. Rows are ordered by it; equal times
  (one merge-train push) keep first-parent order. Merge-train commit dates in
  `git log` are earlier than `mergedAt` (the train is built, then pushed).
- base sha: the merge commit's first parent (`git log -1 --format=%P`).
- depends_on: from the ```` ```meta ```` block of `build-start/issues/U3.<n>-*.md`
  where that file exists (U3.00-U3.21), else from the ```` ```meta ```` block of
  the GitHub issue body (U3.22-U3.32).

| # | id | PR | merge commit | merge time | base sha | depends_on | state |
|---|---|---|---|---|---|---|---|
| 1 | U3.25 | #359 (merge-train `factory/merge-train-20261129-005237`) | `217a9c03` | 2026-11-29 00:55:33 | `3ac1d6ed` | U2.39, U2.40, U2.41, U2.42, U2.43, U2.44, U2.45 | merged (issue #224 closed) |
| 2 | U3.26 | #488 | `9be2fe7c` | 2026-12-04 16:48:05 | `6009f316` | U2.44, U0.13 | merged (issue #225 closed) |
| 3 | U3.23 | #520 | `5988cc94` (off first-parent; carried by `890fd61c`) | 2026-12-04 22:51:00 | `aefac72e` | U2.27, U2.30, U2.37 | merged (issue #210 closed) |
| 4 | U3.24 | #519 | `d9c4915e` (off first-parent; carried by `890fd61c`) | 2026-12-04 23:46:15 | `3a4c4bdc` | U2.27, U2.37 | merged (issue #211 closed) |
| 5 | U3.27 | #577 | `945529c5` | 2026-12-05 22:23:32 | `7b3feacb` | U2.47, U2.48, U2.49 | merged (issue #374 closed) |
| 6 | U3.28 | #578 | `710747e0` | 2026-12-05 23:30:00 | `945529c5` | U2.47, U2.48 | merged, PR titled "slice 1" (issue #376 closed) |
| 7 | U3.30 | #598 (merge-train `factory/merge-train-20261206-031807`) | `b83a1f84` | 2026-12-06 04:00:29 | `641d4040` | U2.51, U2.52 | merged, PR titled "slice 1" (issue #400 closed) |
| 8 | U3.29 | #620 | `39f5c5cd` | 2026-12-06 07:40:32 | `3349ee66` | U2.51, U2.52, U2.53 | merged (issue #399 closed) |
| 9 | U3.31 | #602 (merge-train `factory/merge-train-20261206-094404`) | `e75f59e8` | 2026-12-06 10:23:57 | `02238517` | U2.54, U2.55, U2.56, U2.57, U2.58, U2.59, U2.60 | merged, PR titled "slice 1" (issue #405 closed) |
| 10 | U3.32 | #664 (merge-train `factory/merge-train-20261207-052235`) | `bd072774` | 2026-12-07 05:47:24 | `90a18638` | U2.61, U2.62, U2.63, U2.64, U2.65 | merged, PR titled "slice 1" (issue #596 closed) |
| 11 | U3.10 | #757 | `4d3ec350` | 2026-12-11 08:19:30 | `427c4c87` | U2.00 | merged (issue #176 closed) |
| 12 | U3.11 | #760 | `dbda87ce` | 2026-12-11 09:18:15 | `4d3ec350` | U2.00 | merged (issue #177 closed) |
| 13 | U3.13 | #761 (merge-train `factory/merge-train-20261211-093847`) | `921cc81d` | 2026-12-11 10:14:29 | `63199774` | U2.00 | merged (issue #183 closed) |
| 14 | U3.01 | #308 (merge-train `factory/merge-train-20261211-113702`) | `c21402dd` | 2026-12-11 12:17:57 | `921cc81d` | U2.00 | merged (issue #164 open) |
| 15 | U3.14 | #762 (merge-train `factory/merge-train-20261211-113702`) | `888421c6` | 2026-12-11 12:17:57 | `c21402dd` | U2.00 | merged (issue #184 closed) |
| 16 | U3.03 | #754 | `e9d0e7ae` | 2026-12-11 13:11:32 | `888421c6` | U2.00 | merged (issue #169 closed) |
| 17 | U3.02b | #756 | `db0de41b` | 2026-12-11 14:02:43 | `e9d0e7ae` | U2.00 | merged (issue #167 closed) |
| 18 | U3.05 | #764 | `6313c0d7` | 2026-12-11 14:18:48 | `db0de41b` | U2.00 | merged (issue #171 closed) |
| 19 | U3.02a | #755 | `d71e48b3` | 2026-12-11 14:25:35 | `6313c0d7` | U2.00 | merged (issue #166 open) |
| 20 | U3.04 | #763 | `e58e591a` | 2026-12-11 15:51:29 | `d71e48b3` | U2.00 | merged (issue #170 closed) |
| 21 | U3.06 | #766 (merge-train `factory/merge-train-20261211-161931`) | `4ebbf3b6` | 2026-12-11 16:32:12 | `e58e591a` | U2.00 | merged (issue #172 closed) |
| 22 | U3.15 | #767 (merge-train `factory/merge-train-20261211-161931`) | `c0853b5c` | 2026-12-11 16:32:12 | `4ebbf3b6` | U2.00 | merged (issue #185 closed) |
| 23 | U3.07 | #765 (merge-train `factory/merge-train-20261211-161931`) | `43c8dd8f` | 2026-12-11 16:32:12 | `c0853b5c` | U2.00 | merged (issue #173 closed) |
| 24 | U3.12a | #768 | `236fd3ba` | 2026-12-11 17:13:39 | `43c8dd8f` | U2.00, U3.02a | merged (issue #179 closed) |
| 25 | U3.02c | #358 | `7c0ea06f` | 2026-12-11 17:34:03 | `236fd3ba` | U2.00 | merged (issue #168 closed) |
| 26 | U3.08 | #759 (merge-train `factory/merge-train-20261211-173717`) | `aebebd94` | 2026-12-11 18:08:20 | `7c0ea06f` | U2.00 | merged (issue #174 closed) |
| 27 | U3.09 | #758 | `04b75c0b` | 2026-12-11 19:59:54 | `aebebd94` | U2.00 | merged (issue #175 closed) |
| 28 | U3.12b | #769 | `2acf63d8` | 2026-12-11 20:12:54 | `04b75c0b` | U2.00, U3.02a | merged (issue #180 closed) |
| 29 | U3.21 | #770 | `823fbf33` | 2026-12-11 20:22:10 | `2acf63d8` | U2.00, U2.24 | merged (issue #191 closed) |
| 30 | U3.12c | #772 | `729d907d` | 2026-12-11 23:59:43 | `823fbf33` | U2.00, U3.02a | merged (issue #181 closed) |
| 31 | U3.22 | #771 | `4fba1a15` | 2026-12-12 02:44:19 | `dba26028` | U2.00, U2.27, U2.28, U2.29, U2.33, U2.35, U2.36, U2.37 | merged (issue #209 closed) |
| 32 | U3.12d | #774 | `8366a31b` | 2026-12-12 03:13:30 | `4fba1a15` | U2.00, U3.02a | merged (issue #182 closed) |
| 33 | U3.02 | none | none | not merged | none | U3.02a, U3.02b, U3.02c | umbrella, owns no files; job `171-u3-02-latency-t0` `stage: rejected`, `pr: null`; issue #165 closed `COMPLETED` 2026-12-12 01:12 UTC with intake REJECT (below) |
| 34 | U3.12 | none | none | not merged | none | U3.12a, U3.12b, U3.12c, U3.12d | umbrella, owns no files; job `187-u3-12-g7-c2` `stage: rejected`, `pr: null`; issue #178 closed `COMPLETED` 2026-12-12 01:12 UTC with intake REJECT (below) |
| 35 | U3.16 | none | none | not merged | none | U3.04, U3.05, U3.06, U3.07 | defect slot D-a; job `186-u3-16-defect-fix` `stage: rejected`; issue #186 closed `NOT_PLANNED` 2026-11-28 06:13 UTC, label `parked-defect-slot` (below) |
| 36 | U3.17 | none | none | not merged | none | U3.04, U3.05, U3.06, U3.07 | defect slot D-b; job `195-u3-17-defect-fix` `stage: rejected`; issue #187 closed `NOT_PLANNED` 2026-11-28 06:14 UTC, label `parked-defect-slot` |
| 37 | U3.18 | none | none | not merged | none | U3.04, U3.05, U3.06, U3.07 | defect slot D-c; job `200-u3-18-defect-fix` `stage: rejected`; issue #188 closed `NOT_PLANNED` 2026-11-28 06:14 UTC, label `parked-defect-slot` |
| 38 | U3.19 | none | none | not merged | none | U3.04, U3.05, U3.06, U3.07 | defect slot D-d; job `194-u3-19-defect-fix` `stage: rejected`; issue #189 closed `NOT_PLANNED` 2026-11-28 06:13 UTC, label `parked-defect-slot` |
| 39 | U3.20 | none | none | not merged | none | U3.04, U3.05, U3.06, U3.07 | defect slot D-e; job `197-u3-20-defect-fix` `stage: rejected`; issue #190 closed `NOT_PLANNED` 2026-11-28 06:14 UTC, label `parked-defect-slot` |
| 40 | U3.00 | this PR | none | not merged | none | U3.01-U3.15, U3.02a-c, U3.12a-d, U3.16-U3.21 | open (issue #163; job `360-u3-00-w3-integrator`, this record) |

## Units that did not merge

- **U3.02 (row 33).** Umbrella: its meta block has `owned_paths: []`,
  `est_h: 0.0` and `depends_on: U3.02a, U3.02b, U3.02c`
  (`build-start/issues/U3.02-latency-t0-t7-per-path.md`). Intake REJECT on #165:
  "This issue is the umbrella id for U3.02. It owns no files ... The real work
  is in the three sub-units". Scope is covered by the split: `03-hld-waves.md`
  line 29 lists "U3.02a-c latency (code/file, cloud/local, UI)", and U3.02a,
  U3.02b and U3.02c merged (rows 19, 17, 25). Covered as a merge; the run
  evidence is not (see `waves/W3/close.md` item 5).
- **U3.12 (row 34).** Umbrella: `owned_paths: []`, `est_h: 0.0`,
  `depends_on: U3.12a, U3.12b, U3.12c, U3.12d`
  (`build-start/issues/U3.12-g7-c2-n-1-000.md`). Intake REJECT on #178: "U3.12
  is an umbrella id ... All the real work lives in the sub-units U3.12a,
  U3.12b, U3.12c and U3.12d". `03-hld-waves.md` line 29 lists "U3.12a-d C2
  n>=1000"; all four merged (rows 24, 28, 30, 32). Covered as a merge; none of
  the four has a live C2 run (close.md item 4).
- **U3.16-U3.20 (rows 35-39).** Each slot was rejected while needs-info. The
  factory comment on #186-#190 (2026-11-28) reads: "Hanuman CEO rulings 28-11
  11:40 IST (ADR-024): if no matching D-<nnn> block exists in 04-lld/03-w3.md
  §2, close this issue. Do not invent defects." No defect was ever assigned
  to them: `grep -rnE 'U3\.(1[6-9]|20)\b' defects/` at `ff8a1d70` returns
  nothing; outside the slot issue files and the INDEX files, the only hit is
  `evidence/U3.07/notes.md` line 18 ("U3.16-20 are assigned, and may mark
  defects `wontfix` or regroup them"), which describes the process, not an
  assignment. `defects/` now holds 136 `D-*.md` files, every one `status:
  open`, and no `D-*-fix.md` file (`ls defects/*-fix.md` -> none); these
  defects arrived after the slots closed (sweeps U3.04-U3.07 merged 2026-12-11)
  and have no fix unit yet. close.md item 1 records that gap.
- **U3.00 (row 40).** This record.

## Other `wave:3`-labelled ids (not U3 ids)

| id | PR | merge commit | merge time | base sha | depends_on | state |
|---|---|---|---|---|---|---|
| U4.01 | #773 (merge-train `factory/merge-train-20261212-002825`) | `dba26028` | 2026-12-12 01:07:35 | `729d907d` | U2.00z, U2.00 | merged (issue #537 closed) |
| U4.02 | none | none | not merged | none | U4.01, U2.00 | open (issue #538, labels `wave:3,release`, no factory job, no comments) |

U4.01a is CR-077 (PR #656); it is in `waves/W3/cr/INDEX.md`.

Duplicate issues (one row per id): U3.27 #374 (merged) and #375
(`NOT_PLANNED`); U3.28 #376 (merged) and #377 (`NOT_PLANNED`).

Issue states: U3.01's issue #164 and U3.02a's issue #166 are still `OPEN`
although PRs #308 and #755 merged (rows 14, 19); the last comment on each is
the factory "holdout lane" note.

Slices: rows 6, 7, 9 and 10 merged PRs titled "slice 1". Their issues are
closed. U3.31's intake ACCEPT (#405, 2026-12-03 13:26 UTC) left the benches
"for a follow-up issue"; this record does not track that follow-up.

## Merge-order check

Method: for every merged row, every id in its `depends_on` column was looked
up (W3 rows above; W2 rows in `waves/W2/queue.md`; U2.00 = PR #752
`427c4c87`; U0.13 = PR #228 `7dbe2862`) and tested with `git merge-base
--is-ancestor <dependency merge> <unit merge>`: 72 pairs over 33 merged ids
(U3 rows 1-32 plus U4.01).

Dependency breaches (a unit merged before a unit in its `depends_on`):
- **U3.25 (row 1, `217a9c03`, 2026-11-29 00:55) merged before all seven of its
  dependencies**: U2.39 (`cb745dd3`, 2026-12-04 13:10), U2.40 (`2c467245`,
  13:31), U2.41 (`01879ef6`, 13:56), U2.42 (`b3ba9b8e`, 13:45), U2.43
  (`9de5f83b`, 14:39), U2.44 (`e06bd1a9`, 15:26) and U2.45 (`d92d023d`,
  2026-12-05 01:32). None of the seven is an ancestor of `217a9c03`. U3.25
  changed only `tests/e2e/outbound/**` and `evidence/U3.25/**` (7 files).

No other breach. Every other dependency, including U2.00 (`427c4c87`,
2026-12-11 00:44) for U3.01-U3.15, U3.21, U3.22 and U4.01, and U3.02a
(`d71e48b3`) for U3.12a-d, is an ancestor of the unit's merge commit.

Order rules in `04-lld/02-shared-files.md` and `04-lld/03-w3.md`:
- `02-shared-files.md` §5 is the W2 merge protocol; neither file states a
  W3 merge sequence. Rules that bear on W3 merges, checked:
  - §4 hand-over "the earlier owner is closed first": U1.104 (#117) closed
    2026-11-27 18:56 UTC, before U3.10 (row 11) took over `ops/promote.sh`
    and `ops/promote.ps1`. Followed.
  - §1 `ops/bench/common/**` "read-only in W3" and `deploy/backup/**`,
    `deploy/restore-drill/**` read-only for U3.21: no W3 merge changed them
    (`git diff --name-only <base> <merge>` per row; close.md item 3). Followed.
  - `03-w3.md` §2 "U3.16-20 first, then queue" for defect fixes: no fix unit
    has merged (rows 35-39, no `D-*-fix.md`). Not reached.
- For reference, `.claude/agents/merger.md` line 29 ("W3: U3.01-03 (P) first,
  sweeps U3.04-07, evidence U3.08-15, defect slots U3.16-20") was not
  followed. Departures: U3.10 (row 11), U3.11 (row 12) and U3.13 (row 13)
  merged before any of U3.01-03; U3.14 (row 15) and U3.05 (row 18) before
  U3.02a (row 19) and U3.02c (row 25); U3.04 (row 20), U3.06, U3.15, U3.07
  (rows 21-23) and U3.12a (row 24) before U3.02c. No dependency broke from
  these departures (the check above).

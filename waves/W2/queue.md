# W2 merge queue (record)

U2.00 W2 integrator, 2026-12-10. 78 W2 unit ids reached `main`; 4 did not
(U2.13a, U2.15v, U2.23, U2.00 itself). This file records that history; it
does not change it.

Source of every value:

```
gh issue list --label wave:2 --state all --limit 300 --json number,title,state,labels
ls factory/jobs/*-u2-*/job.json                  # main checkout; fields issue, pr, stage
gh pr view <n> --json state,mergeCommit,mergedAt,headRefName,headRefOid
git log --first-parent --merges --reverse --format='%h %p %ad %s' --date=format-local:'%Y-%m-%d %H:%M:%S' origin/main   # TZ=Asia/Kolkata
git merge-base --is-ancestor <sha> <first-parent commit>   # which first-parent commit carried an off-first-parent merge
```

run at `origin/main` = `88bcb7bffb87220f0ae71198f828d057c3d0a2da`
(`88bcb7bf`, merge of PR #751, 2026-12-10 23:25 +0530). A unit id is every
distinct `U2.<x>` title prefix among the 174 `wave:2` issues (81 ids, which
include U2.00p/a-j/q/z, U2.13a, U2.15v and U2.21a), plus U2.23 (held, no
issue). Each merged unit maps to its job in `factory/jobs/<job>/job.json`
(`stage: merged`, `pr`); every one of those PRs is `MERGED` in `gh pr view`.

Columns:
- PR: the job's PR. For merge-train rows the PR is from `job.json` `pr`,
  confirmed with `gh pr view <n> --json state,mergeCommit` (state `MERGED`,
  GitHub's merge commit is the one in the merge commit column), then the
  merge-train branch.
- merge commit: GitHub's `mergeCommit` for the PR. Three rows landed by
  fast-forward of the unit branch onto `main` (U2.13, U2.43, U2.56); for those
  the column gives the unit's head commit on the first-parent line and
  GitHub's `mergeCommit` (a merge-train commit pushed on top of it).
- "off first-parent; carried by `<sha>`": the merge commit is an ancestor of
  `origin/main` but not on its first-parent line. Two later fast-forwards of
  a branch that had merged `origin/main` into itself (`890fd61c` and
  `f4e7bec4`, both `Merge remote-tracking branch 'origin/main' into
  factory/243-u2-56-m18-m26`; `107b9200`, the same for
  `factory/329-cr-090-db-guard`) moved those merges onto a second parent.
  `<sha>` is the first first-parent commit that contains the merge.
- merge time: GitHub `mergedAt`, +0530. Rows are ordered by it (the time the
  unit reached `main`; first-parent commit dates are not monotonic here
  because of the fast-forwards above).
- base sha: the merge commit's first parent; for the three fast-forward rows,
  the `main` commit the unit branch was based on.
- depends_on: from the ```` ```meta ```` block of
  `build-start/issues/U2.<n>-*.md` where that file exists (U2.00-U2.24), else
  from the ```` ```meta ```` block of the GitHub issue body.

| # | id | PR | merge commit | merge time | base sha | depends_on | state |
|---|---|---|---|---|---|---|---|
| 1 | U2.58 | #428 (merge-train `factory/merge-train-20261204-073805`) | `b48313a6` | 2026-12-04 07:39:41 | `a83e0dd2` | (none) | merged (issue #417 closed) |
| 2 | U2.59 | #430 | `8b8f2b66` | 2026-12-04 09:06:26 | `d1cfeb7b` | U2.58 | merged (issue #418 closed) |
| 3 | U2.20 | #431 | `19459511` | 2026-12-04 09:16:10 | `8b8f2b66` | U1.0 | merged (issue #159 closed) |
| 4 | U2.21 | #434 | `d9aa4c5c` | 2026-12-04 09:19:38 | `19459511` | U1.0 | merged (issue #160 closed) |
| 5 | U2.19 | #433 | `ffbbbad2` | 2026-12-04 09:26:03 | `d9aa4c5c` | U1.0 | merged (issue #158 closed) |
| 6 | U2.22 | #312 | `a6e7f547` | 2026-12-04 10:45:52 | `c1fdd673` | U2.21 | merged (issue #161 open) |
| 7 | U2.37 | #439 | `8b698c51` | 2026-12-04 11:08:39 | `a6e7f547` | U1.0, U0.7, U0.9 | merged (issue #207 closed) |
| 8 | U2.31 | #443 | `64bdcb8b` | 2026-12-04 11:42:47 | `83ff32d4` | U2.37 | merged (issue #201 closed) |
| 9 | U2.30 | #447 | `c2a34121` | 2026-12-04 11:57:44 | `64bdcb8b` | U2.37 | merged (issue #200 closed) |
| 10 | U2.25 | #444 (merge-train `factory/merge-train-20261204-115926`) | `6b1cd7fb` | 2026-12-04 12:06:35 | `41ee0304` | U2.37 | merged (issue #195 closed) |
| 11 | U2.26 | #442 (merge-train `factory/merge-train-20261204-115926`) | `41ee0304` | 2026-12-04 12:06:35 | `c2a34121` | U2.37 | merged (issue #196 closed) |
| 12 | U2.32 | #448 | `973299b8` | 2026-12-04 12:12:39 | `6b1cd7fb` | U2.37 | merged (issue #202 closed) |
| 13 | U2.01 | #449 | `9be197af` | 2026-12-04 12:22:44 | `973299b8` | U1.0 | merged (issue #140 closed) |
| 14 | U2.34 | #450 | `9e86907e` | 2026-12-04 12:26:26 | `9be197af` | U2.37 | merged (issue #204 closed) |
| 15 | U2.33 | #451 | `b4adc7ed` | 2026-12-04 12:30:36 | `9e86907e` | U2.30, U2.37 | merged (issue #203 closed) |
| 16 | U2.38 | #453 | `d51ebc39` | 2026-12-04 12:36:55 | `b4adc7ed` | U2.37 | merged (issue #208 closed) |
| 17 | U2.35 | #452 | `b350bc37` | 2026-12-04 12:38:45 | `d51ebc39` | U2.37 | merged (issue #205 closed) |
| 18 | U2.07 | #454 | `9465127a` | 2026-12-04 13:02:31 | `b350bc37` | U2.01 | merged (issue #146 closed) |
| 19 | U2.39 | #461 | `cb745dd3` | 2026-12-04 13:10:23 | `9465127a` | U1.0, U2.37, U2.38 | merged (issue #217 closed) |
| 20 | U2.40 | #464 | `2c467245` | 2026-12-04 13:31:43 | `cb745dd3` | U2.39 | merged (issue #218 closed) |
| 21 | U2.16 | #463 | `7f758238` | 2026-12-04 13:36:30 | `2c467245` | U2.07 | merged (issue #155 closed) |
| 22 | U2.42 | #466 | `b3ba9b8e` | 2026-12-04 13:45:22 | `2ea4d765` | U2.39 | merged (issue #220 closed) |
| 23 | U2.41 | #471 | `01879ef6` | 2026-12-04 13:56:06 | `b3ba9b8e` | U2.39 | merged (issue #219 closed) |
| 24 | U2.43 | #474 | `9de5f83b` (fast-forward, then merge-train `merge-train-20261204-142824` on top; GitHub `mergeCommit` `36492141`) | 2026-12-04 14:39:33 | `01879ef6` | U2.39, U2.40, U2.42 | merged (issue #221 closed) |
| 25 | U2.04 | #478 | `1fa1d098` | 2026-12-04 14:55:25 | `36492141` | U2.01 | merged (issue #143 closed) |
| 26 | U2.05 | #475 | `830644b1` | 2026-12-04 14:59:00 | `1fa1d098` | U2.01 | merged (issue #144 closed) |
| 27 | U2.03 | #476 | `e688810e` | 2026-12-04 15:16:04 | `830644b1` | U2.01 | merged (issue #142 closed) |
| 28 | U2.44 | #479 | `e06bd1a9` | 2026-12-04 15:26:08 | `e688810e` | U2.39, U2.40, U2.41, U0.13 | merged (issue #222 closed) |
| 29 | U2.06 | #481 | `0de68926` | 2026-12-04 15:46:26 | `4ed0ac04` | U2.01 | merged (issue #145 closed) |
| 30 | U2.54 | #484 | `28a5db50` | 2026-12-04 16:00:40 | `0de68926` | U1.65, U2.40, U1.41 | merged (issue #403 closed) |
| 31 | U2.10 | #482 | `ba98cc06` | 2026-12-04 16:13:58 | `28a5db50` | U2.04 | merged (issue #149 closed) |
| 32 | U2.02 | #477 (merge-train `factory/merge-train-20261204-162931`) | `6009f316` | 2026-12-04 16:43:02 | `ba98cc06` | U2.01 | merged (issue #141 closed) |
| 33 | U2.55 | #489 (merge-train `factory/merge-train-20261204-165408`) | `18119472` | 2026-12-04 17:02:56 | `0c38184d` | U2.54 | merged (issue #404 closed) |
| 34 | U2.08 | #492 (merge-train `factory/merge-train-20261204-183519`) | `c24107aa` | 2026-12-04 18:49:06 | `312ff6ef` | U2.01, U2.02 | merged (issue #147 closed) |
| 35 | U2.09 | #490 (merge-train `factory/merge-train-20261204-183519`) | `762a2a56` | 2026-12-04 18:49:06 | `c24107aa` | U2.01, U2.02 | merged (issue #148 closed) |
| 36 | U2.14 | #491 (merge-train `factory/merge-train-20261204-183519`) | `7288f305` | 2026-12-04 18:49:06 | `762a2a56` | U2.01, U2.02, U2.03 | merged (issue #153 closed) |
| 37 | U2.57 | #494 (merge-train `factory/merge-train-20261204-183519`) | `61be777a` | 2026-12-04 18:49:06 | `7288f305` | U2.25, U2.26 | merged (issue #416 closed) |
| 38 | U2.27 | #493 | `3d699a71` | 2026-12-04 18:58:09 | `61be777a` | U2.25, U2.26, U2.30, U2.31, U2.32 | merged (issue #197 closed) |
| 39 | U2.11 | #510 (merge-train `factory/merge-train-20261204-212553`) | `10570bf4` (off first-parent; carried by `890fd61c`) | 2026-12-04 22:08:35 | `3a700722` | U2.09 | merged (issue #150 closed) |
| 40 | U2.29 | #522 | `26a4a8b1` (off first-parent; carried by `890fd61c`) | 2026-12-04 22:40:36 | `10570bf4` | U2.27 | merged (issue #199 closed) |
| 41 | U2.18 | #524 | `aefac72e` (off first-parent; carried by `890fd61c`) | 2026-12-04 22:48:05 | `26a4a8b1` | U2.14 | merged (issue #157 closed) |
| 42 | U2.12 | #517 | `3a4c4bdc` (off first-parent; carried by `890fd61c`) | 2026-12-04 23:23:03 | `5988cc94` | U2.08 | merged (issue #151 closed) |
| 43 | U2.15 | #518 (merge-train `factory/merge-train-20261204-234654`) | `30a0d958` (off first-parent; carried by `890fd61c`) | 2026-12-05 00:00:23 | `d6a2165d` | U2.14 | merged (issue #154 closed) |
| 44 | U2.00p | #526 (merge-train `factory/merge-train-20261205-003214`) | `77244386` (off first-parent; carried by `f4e7bec4`) | 2026-12-05 00:57:57 | `75d59c04` | (none) | merged (issue #496 closed) |
| 45 | U2.45 | #530 | `d92d023d` (off first-parent; carried by `f4e7bec4`) | 2026-12-05 01:32:40 | `77244386` | U2.39, U2.40, U2.41, U2.42, U2.43, U2.44 | merged (issue #223 closed) |
| 46 | U2.00a | #532 | `f97975c1` (off first-parent; carried by `f4e7bec4`) | 2026-12-05 03:13:00 | `d92d023d` | U2.00p, U2.04 | merged (issue #498 closed) |
| 47 | U2.00c | #541 (merge-train `factory/merge-train-20261205-031334`) | `8d98c93f` (off first-parent; carried by `f4e7bec4`) | 2026-12-05 04:35:00 | `1c20843f` | U2.00p, U2.05 | merged (issue #500 closed) |
| 48 | U2.24 | #531 (merge-train `factory/merge-train-20261205-031334`) | `1c20843f` (off first-parent; carried by `f4e7bec4`) | 2026-12-05 04:35:00 | `f97975c1` | U2.15 | merged (issue #162 closed) |
| 49 | U2.00f | #542 | `f76f6cfd` (off first-parent; carried by `f4e7bec4`) | 2026-12-05 04:46:44 | `8d98c93f` | U2.00p, U2.06 | merged (issue #503 closed) |
| 50 | U2.00b | #540 | `3719e71c` (off first-parent; carried by `f4e7bec4`) | 2026-12-05 05:41:29 | `f76f6cfd` | U2.00p, U2.04 | merged (issue #499 closed) |
| 51 | U2.00g | #544 | `d1653548` (off first-parent; carried by `f4e7bec4`) | 2026-12-05 06:34:42 | `3719e71c` | U2.00p, U2.06 | merged (issue #504 closed) |
| 52 | U2.00h | #547 | `af60fe88` (off first-parent; carried by `f4e7bec4`) | 2026-12-05 08:25:38 | `0dcea274` | U2.00p, U2.06 | merged (issue #505 closed) |
| 53 | U2.00i | #545 | `9dff5e78` (off first-parent; carried by `f4e7bec4`) | 2026-12-05 08:35:22 | `af60fe88` | U2.00p, U2.06 | merged (issue #506 closed) |
| 54 | U2.00e | #543 | `74919c1a` (off first-parent; carried by `f4e7bec4`) | 2026-12-05 08:44:18 | `9dff5e78` | U2.00p, U2.05 | merged (issue #502 closed) |
| 55 | U2.21a | #511 | `67395fbf` (off first-parent; carried by `f4e7bec4`) | 2026-12-05 08:55:32 | `a65405b1` | U2.21 | merged (issue #435 closed) |
| 56 | U2.00d | #546 | `aa37ec80` (off first-parent; carried by `f4e7bec4`) | 2026-12-05 09:50:35 | `5a68d168` | U2.00p, U2.05 | merged (issue #501 closed) |
| 57 | U2.00j | #549 | `ce417e41` (off first-parent; carried by `f4e7bec4`) | 2026-12-05 10:11:36 | `aa37ec80` | U2.00p, U2.02, U2.08 | merged (issue #507 closed) |
| 58 | U2.46 | #551 | `7b595ae5` (off first-parent; carried by `f4e7bec4`) | 2026-12-05 10:30:18 | `ce417e41` | U1.0, U0.13, U2.39, U2.40, U2.41, U2.42, U2.43, U2.44, U2.45 | merged (issue #366 closed) |
| 59 | U2.56 | #523 | `f4e7bec4` (fast-forward, then merge-train `merge-train-20261205-133756` on top; GitHub `mergeCommit` `c2d85702`) | 2026-12-05 14:00:28 | `7b595ae5` | U2.54, U2.57 | merged (issue #415 closed) |
| 60 | U2.49 | #558 | `ea6f70aa` | 2026-12-05 15:17:48 | `24e6009b` | U2.46, U1.85 | merged (issue #372 closed) |
| 61 | U2.47 | #560 | `ed089024` | 2026-12-05 15:36:00 | `ea6f70aa` | U2.46, U2.44 | merged (issue #368 closed) |
| 62 | U2.60 | #566 | `ff4962a7` | 2026-12-05 16:24:13 | `b8142e16` | U2.56 | merged (issue #419 closed) |
| 63 | U2.17 | #432 (merge-train `factory/merge-train-20261205-173831`) | `bf7812f9` | 2026-12-05 18:13:26 | `6f25b3fa` | U1.0 | merged (issue #156 closed) |
| 64 | U2.48 | #569 | `485c5f52` | 2026-12-05 18:36:56 | `bf7812f9` | U2.46, U2.47 | merged (issue #370 closed) |
| 65 | U2.13 | #509 | `aff0e115` (fast-forward, then merge-train `merge-train-20261205-212640` on top; GitHub `mergeCommit` `15f9fceb`) | 2026-12-05 21:56:28 | `43fc1055` | U2.08 | merged (issue #152 closed) |
| 66 | U2.28 | #561 (merge-train `factory/merge-train-20261205-212640`) | `15f9fceb` | 2026-12-05 21:56:28 | `aff0e115` | U2.01, U2.27 | merged (issue #198 closed) |
| 67 | U2.50 | #571 | `7b3feacb` | 2026-12-05 22:11:48 | `15f9fceb` | U1.0, U0.13, U2.46, U2.47, U2.48, U2.49 | merged (issue #395 closed) |
| 68 | U2.36 | #580 | `fdfd185a` | 2026-12-06 00:24:19 | `710747e0` | U2.10, U2.28 | merged (issue #206 closed) |
| 69 | U2.52 | #582 | `e087d369` | 2026-12-06 00:32:15 | `fdfd185a` | U2.50, U2.37, U2.26 | merged (issue #397 closed) |
| 70 | U2.51 | #581 | `ca29305e` | 2026-12-06 00:39:17 | `e087d369` | U2.50, U2.44, U2.41 | merged (issue #396 closed) |
| 71 | U2.53 | #599 | `8142893f` | 2026-12-06 05:14:21 | `a8ba6ddf` | U2.50, U2.51, U2.52 | merged (issue #398 closed) |
| 72 | U2.61 | #633 | `64fb6be7` | 2026-12-06 15:19:53 | `ad8cc8ef` | U2.50, U2.52, U2.54, U2.56 | merged (issue #591 closed) |
| 73 | U2.62 | #634 | `2c1cdaf6` | 2026-12-06 16:40:57 | `64fb6be7` | U2.61 | merged (issue #592 closed) |
| 74 | U2.63 | #637 | `e8a898d5` | 2026-12-06 17:17:07 | `2c1cdaf6` | U2.61, U2.62 | merged (issue #593 closed) |
| 75 | U2.64 | #638 | `571911c9` | 2026-12-06 20:33:12 | `c80de388` | U2.61, U2.63, U2.57 | merged (issue #594 closed) |
| 76 | U2.65 | #651 | `f470a85e` | 2026-12-06 22:48:26 | `571911c9` | U2.61 | merged (issue #595 closed) |
| 77 | U2.00z | #623 | `d8c97201` | 2026-12-06 23:11:10 | `f470a85e` | U2.00a, U2.00b, U2.00c, U2.00d, U2.00e, U2.00f, U2.00g, U2.00h, U2.00i, U2.00j, U2.02, U2.04, U2.05, U2.06, U2.07, U2.08, U2.09, U2.28, U2.45, U2.46, U2.48, U2.49, U2.53 | merged (issue #508 closed) |
| 78 | U2.00q | #672 | `034f3204` (off first-parent; carried by `107b9200`) | 2026-12-07 20:33:53 | `5712ef4b` | U2.00z | merged (issue #617 closed) |
| 79 | U2.13a | none | none | not merged | none | U2.13 | `factory:needs-human` + `deferred` (issue #576 open; job `287-u2-13a-live-ac` `stage: needs-human`, `pr: null`; parked post-go-live, comment 2026-12-07 01:11 UTC) |
| 80 | U2.15v | none | none | not merged | none | (no ```` ```meta ```` block) | deferred (issue #539 open, labels `wave:2,deferred`; no factory job; G-VPS probe, "not blocking") |
| 81 | U2.23 | none | none | not merged | none | (no issue) | held by Lakshmana (`04-lld/02-shared-files.md` lines 18 and 50, `03-hld-waves.md` line 28); no `wave:2` issue exists |
| 82 | U2.00 | this PR | none | not merged | none | U2.01-U2.22, U2.24, U2.00z | open (issue #139; job `282-u2-00-w2-integrator`, this record) |

Duplicate issues (one row per id): U2.46 #366 (merged) and #367 (`NOT_PLANNED`);
U2.47 #368 (merged) and #369 (`NOT_PLANNED`); U2.48 #370 (merged) and #371
(`NOT_PLANNED`); U2.49 #372 (merged) and #373 (`NOT_PLANNED`). The same id also
heads these non-unit `wave:2` issues, which have no row of their own: U2.07
defects #455-#460, U2.53 defects #603-#608 and the U2.16 follow-up #465 (job
`252-u2-16-follow-up`, PR #473, merged in merge train
`factory/merge-train-20261204-142824` at `36492141`, the same train commit as
row 24).

Issue states: U2.22's issue #161 is still `OPEN` although PR #312 merged (row
6); Lakshmana 2026-12-04 23:54 IST on #161: "job 145 already merged (PR #312)
... The GitHub issue is still open after a job-merge; merger can close it."
U2.02's issue body lists `depends_on: U2.01, U0.13`; its
`build-start/issues/` file lists `U2.01` only (used above). U2.00's file has
no `U2.00z`; its issue body adds it (used above).

Dependency order: no unit merged before one of its `depends_on`. Every W2 id
in a `depends_on` column has a lower row number than the row that names it
(checked for all 78 merged rows); the U1/U0 ids (U1.0, U1.41, U1.65, U1.85,
U0.7, U0.9, U0.13) all merged in W0/W1 before row 1.

Merge protocol order, `04-lld/02-shared-files.md` §5 (U2.01 -> U2.02/03 ->
U2.04-09 -> U2.14-20, with U2.14/U2.15 after G-VPS, then U2.24 -> U2.21-22):
not followed. Exceptions:
- U2.20 (row 3), U2.21 (row 4), U2.19 (row 5) and U2.22 (row 6) merged before
  U2.01 (row 13). Their `depends_on` is U1.0 / U2.21 only, so no dependency
  broke.
- U2.07 (row 18), U2.04 (row 25), U2.05 (row 26) and U2.06 (row 29) merged
  before U2.02 (row 32); U2.07, U2.04 and U2.05 also before U2.03 (row 27).
- U2.16 (row 21) merged before U2.14 (row 36); U2.17 (row 63) merged after
  U2.21/U2.22 and after the U2.00a-j slice.
- G-VPS: no G-VPS evidence exists (`evidence/U2.15/gvps.json` is absent at
  `88bcb7bf`). U2.14 (row 36, 2026-12-04 18:49) and U2.15 (row 43, 2026-12-05
  00:00) merged without it, and before the G-PC evidence that replaced it
  (CR-052, PR #550, `a65405b1`, 2026-12-05 08:50; `evidence/U2.15/gpc.json`).
  The replacement decision is recorded on #539: "Dipen 01:17 replaced the
  G-VPS pre-merge gate with G-PC on prediator" (05-12), after both merges.
- U2.24 (row 48) merged after U2.15 (row 43), as §5 asks.
- U2.23 held (row 82), as §5 states.

`04-lld/12-delta-u2-00-split.md` §4 order (U2.00p first; U2.00a-j once
their wire unit merged; U2.00c/U2.00d after CR-049; U2.00d after CR-048;
U2.00z after all of them; then #139): followed. U2.00p (row 44) merged before
every U2.00a-j row (46-57); each U2.00a-j row comes after its wire unit (U2.04
row 25, U2.05 row 26, U2.06 row 29, U2.02 row 32, U2.08 row 34); CR-049 (PR
#525, `75d59c04`, 2026-12-05 00:11) and CR-048 (PR #521, `d6a2165d`, 2026-12-05
00:00) merged before U2.00c (row 47) and U2.00d (row 56); U2.00z (row 77)
merged after all of U2.00a-j. U2.00q (row 78, RULING-0720) merged after
U2.00z. U2.00 (#139) is this record.

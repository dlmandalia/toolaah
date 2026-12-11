# W1 merge queue (record)

U1.0 W1 integrator, 2026-12-04. 109 of the 110 W1 units (U1.1 to U1.109)
reached `main` as first-parent merge commits, either as `Merge pull request`
commits or through merge-train branches. U1.110 never merged. This file
records that history; it does not change it.

Source of every value:

```
git log --first-parent --merges --reverse --format='%h %p %ad %s' --date=format-local:'%Y-%m-%d %H:%M:%S' origin/main   # TZ=Asia/Kolkata
gh pr view <n> --json state,mergeCommit   # merge-train rows only
```

run at `origin/main` = `b573609abc50c4e575b0da48a86bebeaf2fb4a52`
(`b573609`, 2026-12-04). A row is a unit merge when the merge subject names a
`factory/<job>-u1-<k>-...` branch; CR branches that also contain `-u1-`
(`factory/240-cr-036-u1-23`, `factory/242-cr-038-u1-41`) are left out and
listed in `waves/W1/cr/INDEX.md`. "base sha" is the merge commit's first
parent (the `main` it merged onto). Times are +0530. `depends_on` comes from
the ```` ```meta ```` block of `build-start/issues/U1.<n>-*.md`.

PR column: for `Merge pull request #<n>` rows the number is from the merge
message. Merge-train commits carry no PR number, so those rows give the job's
PR from `factory/jobs/<job>/job.json` `pr`, confirmed with `gh pr view <n>
--json state,mergeCommit` (state and the merge commit GitHub reports), then
the merge-train branch. In every merge-train row GitHub's merge commit is the
same as the first-parent commit in the merge commit column.

| # | id | PR | merge commit | merge time | base sha | depends_on | state |
|---|---|---|---|---|---|---|---|
| 1 | U1.102 | #235 | `14bce94` | 2026-11-28 00:19:21 | `03e04de` | U0.0 | merged |
| 2 | U1.104 | #237 | `0e42215` | 2026-11-28 00:26:25 | `14bce94` | U0.0 | merged |
| 3 | U1.109 | #233 | `05dfec5` | 2026-11-28 00:35:52 | `0e42215` | U0.0 | merged |
| 4 | U1.101 | #243 | `3f24a88` | 2026-11-28 00:40:44 | `05dfec5` | U0.0 | merged |
| 5 | U1.100 | #236 | `c98924d` | 2026-11-28 00:43:48 | `3f24a88` | U0.0 | merged |
| 6 | U1.81 | #241 | `2028c40` | 2026-11-28 00:48:24 | `c98924d` | U0.0 | merged |
| 7 | U1.105 | #239 | `b0698cc` | 2026-11-28 00:51:05 | `2028c40` | U0.0 | merged |
| 8 | U1.80 | #234 | `a5ac4c9` | 2026-11-28 00:54:05 | `b0698cc` | U0.0 | merged |
| 9 | U1.82 | #240 | `f739c60` | 2026-11-28 00:58:18 | `a5ac4c9` | U0.0 | merged |
| 10 | U1.108 | #244 | `4bf1e30` | 2026-11-28 01:02:57 | `f739c60` | U0.0 | merged |
| 11 | U1.106 | #238 | `5f3d7f6` | 2026-11-28 01:09:14 | `4bf1e30` | U0.0 | merged |
| 12 | U1.7 | #265 | `ca6171d` | 2026-11-28 02:56:19 | `4f88bc8` | U0.0 | merged |
| 13 | U1.21 | #280 | `940b104` | 2026-11-28 04:01:59 | `b8d7d6d` | U0.0 | merged |
| 14 | U1.25 | #283 | `e831a49` | 2026-11-28 04:02:45 | `940b104` | U0.0 | merged |
| 15 | U1.12 | #253 | `c24f2b1` | 2026-11-28 04:06:08 | `e831a49` | U0.0 | merged |
| 16 | U1.3 | #266 | `029546e` | 2026-11-28 04:06:58 | `c24f2b1` | U0.0 | merged |
| 17 | U1.24 | #256 | `9d85f86` | 2026-11-28 04:10:52 | `92b1257` | U0.0 | merged |
| 18 | U1.19 | #285 | `be6aa12` | 2026-11-28 04:11:52 | `9d85f86` | U0.0 | merged |
| 19 | U1.11 | #262 | `c3ea127` | 2026-11-28 04:13:38 | `be6aa12` | U0.0 | merged |
| 20 | U1.2 | #276 | `a089bb3` | 2026-11-28 04:15:48 | `c3ea127` | U0.0 | merged |
| 21 | U1.10 | #274 | `313bf6a` | 2026-11-28 04:20:37 | `a089bb3` | U0.0 | merged |
| 22 | U1.16 | #257 | `052152f` | 2026-11-28 04:28:53 | `3eec8bb` | U0.0 | merged |
| 23 | U1.35 | #306 | `738a8f1` | 2026-11-28 05:23:54 | `052152f` | U0.0 | merged |
| 24 | U1.41 | #286 | `d3a45a9` | 2026-11-28 05:57:27 | `738a8f1` | U0.0 | merged |
| 25 | U1.13 | #275 (merged at `13bcc5e`) (merge-train `factory/merge-train-20261128-060019`) | `13bcc5e` | 2026-11-28 06:00:45 | `d3a45a9` | U0.0 | merged |
| 26 | U1.5 | #294 (merged at `d230898`) (merge-train `factory/merge-train-20261128-060019`) | `d230898` | 2026-11-28 06:00:53 | `13bcc5e` | U0.0 | merged |
| 27 | U1.8 | #261 (merged at `d1c2ff8`) (merge-train `factory/merge-train-20261128-060019`) | `d1c2ff8` | 2026-11-28 06:01:01 | `d230898` | U0.0 | merged |
| 28 | U1.9 | #252 (merged at `0198ebc`) (merge-train `factory/merge-train-20261128-060019`) | `0198ebc` | 2026-11-28 06:01:09 | `d1c2ff8` | U0.0 | merged |
| 29 | U1.15 | #260 (merged at `4eac5aa`) (merge-train `factory/merge-train-20261128-060337`) | `4eac5aa` | 2026-11-28 06:04:02 | `0198ebc` | U0.0 | merged |
| 30 | U1.17 | #258 (merged at `ad72bf1`) (merge-train `factory/merge-train-20261128-060337`) | `ad72bf1` | 2026-11-28 06:04:10 | `4eac5aa` | U0.0 | merged |
| 31 | U1.20 | #277 (merged at `69e44d2`) (merge-train `factory/merge-train-20261128-060337`) | `69e44d2` | 2026-11-28 06:04:18 | `ad72bf1` | U0.0 | merged |
| 32 | U1.23 | #278 (merged at `f204f30`) (merge-train `factory/merge-train-20261128-060337`) | `f204f30` | 2026-11-28 06:04:26 | `69e44d2` | U0.0 | merged |
| 33 | U1.26 | #293 (merged at `e9658f7`) (merge-train `factory/merge-train-20261128-060704`) | `e9658f7` | 2026-11-28 06:07:31 | `f204f30` | U0.0 | merged |
| 34 | U1.27 | #282 (merged at `ff61bfb`) (merge-train `factory/merge-train-20261128-060704`) | `ff61bfb` | 2026-11-28 06:07:41 | `e9658f7` | U0.0 | merged |
| 35 | U1.29 | #230 (merged at `756886a`) (merge-train `factory/merge-train-20261128-060704`) | `756886a` | 2026-11-28 06:07:48 | `ff61bfb` | U0.0 | merged |
| 36 | U1.30 | #287 (merged at `695ba43`) (merge-train `factory/merge-train-20261128-060704`) | `695ba43` | 2026-11-28 06:07:56 | `756886a` | U0.0 | merged |
| 37 | U1.36 | #316 (merged at `49240a1`) (merge-train `factory/merge-train-20261128-061103`) | `49240a1` | 2026-11-28 06:13:58 | `695ba43` | U0.0 | merged |
| 38 | U1.39 | #313 (merged at `ef03895`) (merge-train `factory/merge-train-20261128-061103`) | `ef03895` | 2026-11-28 06:14:52 | `49240a1` | U0.0 | merged |
| 39 | U1.103 | #242 (merged at `76a04f8`) (merge-train `factory/merge-train-20261128-061103`) | `76a04f8` | 2026-11-28 06:15:39 | `ef03895` | U0.0 | merged |
| 40 | U1.31 | #292 | `d0e25e5` | 2026-11-28 06:22:45 | `76a04f8` | U0.0 | merged |
| 41 | U1.107 | #314 | `4157234` | 2026-11-28 06:23:07 | `d0e25e5` | U0.0 | merged |
| 42 | U1.42 | #289 | `6d54d9d` | 2026-11-28 06:25:06 | `4157234` | U0.0 | merged |
| 43 | U1.50 | #310 | `0729be9` | 2026-11-28 06:52:51 | `44402c3` | U0.0 | merged |
| 44 | U1.48 | #318 | `2ec040f` | 2026-11-28 06:55:47 | `0729be9` | U0.0 | merged |
| 45 | U1.53 | #326 | `20357ff` | 2026-11-28 07:26:27 | `2ec040f` | U0.0 | merged |
| 46 | U1.40 | #304 | `746dbec` | 2026-11-28 07:30:10 | `20357ff` | U0.0 | merged |
| 47 | U1.52 | #327 | `78aa64a` | 2026-11-28 07:33:14 | `746dbec` | U0.0 | merged |
| 48 | U1.54 | #320 | `9f0633a` | 2026-11-28 07:54:55 | `78aa64a` | U0.0 | merged |
| 49 | U1.58 | #231 | `5fd6e98` | 2026-11-28 07:58:07 | `9f0633a` | U0.0 | merged |
| 50 | U1.44 | #290 (merged at `e70fb87`) (merge-train `factory/merge-train-20261128-082203`) | `e70fb87` | 2026-11-28 08:22:38 | `5fd6e98` | U0.0 | merged |
| 51 | U1.46 | #311 (merged at `81ea25d`) (merge-train `factory/merge-train-20261128-082203`) | `81ea25d` | 2026-11-28 08:22:48 | `e70fb87` | U0.0 | merged |
| 52 | U1.63 | #328 (merged at `07f909d`) (merge-train `factory/merge-train-20261128-082203`) | `07f909d` | 2026-11-28 08:22:57 | `81ea25d` | U0.0 | merged |
| 53 | U1.38 | #315 (merged at `e566f41`) (merge-train `factory/merge-train-20261128-085207`) | `e566f41` | 2026-11-28 08:52:54 | `07f909d` | U0.0 | merged |
| 54 | U1.47 | #303 (merged at `e602983`) (merge-train `factory/merge-train-20261128-085207`) | `e602983` | 2026-11-28 08:53:03 | `e566f41` | U0.0 | merged |
| 55 | U1.65 | #330 (merged at `85eaebf`) (merge-train `factory/merge-train-20261128-085207`) | `85eaebf` | 2026-11-28 08:53:12 | `e602983` | U0.0 | merged |
| 56 | U1.66 | #336 (merged at `228567b`) (merge-train `factory/merge-train-20261128-085207`) | `228567b` | 2026-11-28 08:53:22 | `85eaebf` | U0.0 | merged |
| 57 | U1.72 | #335 | `1d2d4bf` | 2026-11-28 08:58:23 | `228567b` | U0.0 | merged |
| 58 | U1.69 | #332 | `bd71aec` | 2026-11-28 09:01:41 | `1d2d4bf` | U0.0 | merged |
| 59 | U1.68 | #334 | `9503454` | 2026-11-28 09:05:01 | `bd71aec` | U0.0 | merged |
| 60 | U1.76 | #339 | `f17fdb6` | 2026-11-28 09:26:44 | `9503454` | U0.0 | merged |
| 61 | U1.55 | #340 | `4f66db3` | 2026-11-28 09:28:26 | `f17fdb6` | U0.0 | merged |
| 62 | U1.60 | #333 | `623f2c3` | 2026-11-28 09:31:46 | `4f66db3` | U0.0 | merged |
| 63 | U1.33 | #325 | `302f81a` | 2026-11-28 09:56:04 | `623f2c3` | U0.0 | merged |
| 64 | U1.45 | #341 | `890761f` | 2026-11-28 09:59:32 | `302f81a` | U0.0 | merged |
| 65 | U1.4 | #271 | `2c5798b` | 2026-11-28 10:57:27 | `890761f` | U0.0 | merged |
| 66 | U1.14 | #291 | `6a62b1a` | 2026-11-28 11:00:55 | `2c5798b` | U0.0 | merged |
| 67 | U1.70 | #345 | `ed25ddd` | 2026-11-28 12:05:16 | `6a62b1a` | U0.0 | merged |
| 68 | U1.71 | #343 | `0b10864` | 2026-11-28 12:15:02 | `ed25ddd` | U0.0 | merged |
| 69 | U1.6 | #342 | `fef03aa` | 2026-11-28 13:31:07 | `e31dc93` | U0.0 | merged |
| 70 | U1.49 | #305 | `396fd71` | 2026-11-28 13:52:32 | `0785eff` | U0.0 | merged |
| 71 | U1.22 | #270 (merged at `0e6a7d1`) (merge-train `factory/merge-train-20261128-150004`) | `0e6a7d1` | 2026-11-28 15:00:37 | `396fd71` | U0.0 | merged |
| 72 | U1.34 | #357 (merged at `be7865a`) (merge-train `factory/merge-train-20261128-150004`) | `be7865a` | 2026-11-28 15:00:44 | `0e6a7d1` | U0.0 | merged |
| 73 | U1.32 | #348 (merged at `0e19ee2`) (merge-train `factory/merge-train-20261128-150004`) | `0e19ee2` | 2026-11-28 15:00:52 | `be7865a` | U0.0 | merged |
| 74 | U1.18 | #269 | `b94e7ba` | 2026-11-28 15:53:08 | `4ce82bb` | U0.0 | merged |
| 75 | U1.28 | #284 | `698d5bc` | 2026-11-28 17:05:28 | `b94e7ba` | U0.0 | merged |
| 76 | U1.37 | #288 (merged at `08be90a`) (merge-train `factory/merge-train-20261128-172806`) | `08be90a` | 2026-11-28 17:28:34 | `698d5bc` | U0.0 | merged |
| 77 | U1.43 | #317 (merged at `5de0b24`) (merge-train `factory/merge-train-20261128-172806`) | `5de0b24` | 2026-11-28 17:28:42 | `08be90a` | U0.0 | merged |
| 78 | U1.61 | #347 (merged at `0a05cf1`) (merge-train `factory/merge-train-20261128-172806`) | `0a05cf1` | 2026-11-28 17:28:50 | `5de0b24` | U0.0 | merged |
| 79 | U1.62 | #361 (merged at `7b4b74c`) (merge-train `factory/merge-train-20261128-172806`) | `7b4b74c` | 2026-11-28 17:28:58 | `0a05cf1` | U0.0 | merged |
| 80 | U1.51 | #362 (merged at `1d0e4a8`) (merge-train `factory/merge-train-20261128-173613`) | `1d0e4a8` | 2026-11-28 17:38:59 | `7b4b74c` | U0.0 | merged |
| 81 | U1.57 | #329 (merged at `3b7bfd8`) (merge-train `factory/merge-train-20261128-180733`) | `3b7bfd8` | 2026-11-28 18:09:39 | `2e1f65a` | U0.0 | merged |
| 82 | U1.64 | #331 (merged at `f8cc4bb`) (merge-train `factory/merge-train-20261128-180733`) | `f8cc4bb` | 2026-11-28 18:09:58 | `3b7bfd8` | U0.0 | merged |
| 83 | U1.79 | #365 (merged at `8065c3a`) (merge-train `factory/merge-train-20261128-192216`) | `8065c3a` | 2026-11-28 19:25:57 | `f8cc4bb` | U0.0 | merged |
| 84 | U1.85 | #337 (merged at `2470a0f`) (merge-train `factory/merge-train-20261128-192216`) | `2470a0f` | 2026-11-28 19:27:10 | `8065c3a` | U0.0 | merged |
| 85 | U1.88 | #349 | `c4966b7` | 2026-11-28 22:15:15 | `2470a0f` | U0.0 | merged |
| 86 | U1.78 | #344 | `fa23f7f` | 2026-11-28 23:08:00 | `c4966b7` | U0.0 | merged |
| 87 | U1.83 | #309 | `f82fcbb` | 2026-11-28 23:26:54 | `fa23f7f` | U0.0 | merged |
| 88 | U1.73 | #381 | `e188e5b` | 2026-11-28 23:40:38 | `f82fcbb` | U0.0 | merged |
| 89 | U1.86 | #307 | `9122144` | 2026-11-28 23:45:43 | `e188e5b` | U0.0 | merged |
| 90 | U1.77 | #380 | `908d43b` | 2026-11-28 23:51:57 | `9122144` | U0.0 | merged |
| 91 | U1.74 | #232 | `43d5449` | 2026-11-29 00:03:30 | `908d43b` | U0.0 | merged |
| 92 | U1.67 | #363 | `6dad927` | 2026-11-29 00:08:43 | `43d5449` | U0.0 | merged |
| 93 | U1.89 | #384 | `6f89b82` | 2026-11-29 00:12:55 | `6dad927` | U0.0 | merged |
| 94 | U1.94 | #389 | `b897e49` | 2026-11-29 00:17:52 | `6f89b82` | U0.0 | merged |
| 95 | U1.56 | #382 | `03d04cf` | 2026-11-29 00:24:33 | `b897e49` | U0.0 | merged |
| 96 | U1.84 | #364 | `bb5aad2` | 2026-11-29 00:28:39 | `03d04cf` | U0.0 | merged |
| 97 | U1.95 | #392 | `724b36d` | 2026-11-29 00:32:26 | `bb5aad2` | U0.0 | merged |
| 98 | U1.96 | #390 | `6bbfdd7` | 2026-11-29 00:36:20 | `724b36d` | U0.0 | merged |
| 99 | U1.97 | #393 | `f37918d` | 2026-11-29 00:40:18 | `6bbfdd7` | U0.0 | merged |
| 100 | U1.91 | #386 | `61e5721` | 2026-11-29 00:44:15 | `f37918d` | U0.0 | merged |
| 101 | U1.99 | #394 | `0598bc9` | 2026-11-29 00:48:33 | `61e5721` | U0.0 | merged |
| 102 | U1.92 | #387 | `c89fbba` | 2026-11-29 00:52:25 | `0598bc9` | U0.0 | merged |
| 103 | U1.93 | #385 (merged at `3ac1d6e`) (merge-train `factory/merge-train-20261129-005237`) | `3ac1d6e` | 2026-11-29 00:53:13 | `c89fbba` | U0.0 | merged |
| 104 | U1.59 | #356 (merged at `d41860f`) (merge-train `factory/merge-train-20261204-004406`) | `d41860f` | 2026-12-04 00:44:23 | `1ec093b` | U0.0 | merged |
| 105 | U1.75 | #338 (merged at `aaeb093`) (merge-train `factory/merge-train-20261204-004406`) | `aaeb093` | 2026-12-04 00:44:28 | `d41860f` | U0.0 | merged |
| 106 | U1.87 | #383 (merged at `8aa2e42`) (merge-train `factory/merge-train-20261204-004406`) | `8aa2e42` | 2026-12-04 00:44:35 | `aaeb093` | U0.0 | merged |
| 107 | U1.90 | #388 (merged at `f1781e8`) (merge-train `factory/merge-train-20261204-004406`) | `f1781e8` | 2026-12-04 00:44:43 | `8aa2e42` | U0.0 | merged |
| 108 | U1.98 | #350 | `2b31ce6` | 2026-12-04 00:49:36 | `f1781e8` | U0.0 | merged |
| 109 | U1.1 | #259 | `aeaf1f3` | 2026-12-04 07:23:14 | `035c28a` | U0.0 | merged |
| 110 | U1.110 | none | none | none | none | U0.0 | rejected at intake (job 124), not merged; issue #123 closed as duplicate (Lakshmana ruling 27-11 21:20) |

Re-lands: none. Each of U1.1 to U1.109 appears exactly once among the
first-parent unit merges of `origin/main`, so every row is the unit's only
merge. (`factory/248-follow-up-re-land`, merged at `b573609`, re-lands CR-034
test coverage, not a W1 unit; see `waves/W1/cr/INDEX.md`.)

Dependency order: no unit merged before one of its `depends_on`. Every W1
unit U1.1 to U1.110 has `depends_on: U0.0` only, and U0.0 (W0 integrator, PR
#229) merged at `03e04de`, which is the base sha of row 1. No W1 unit depends
on another W1 unit, so the order inside W1 is free (`03-hld-waves.md` line 42:
"W1 PRs auto-merge in any order"). U1.1 merged last (row 109, 2026-12-04
07:23:14), which breaks no dependency.

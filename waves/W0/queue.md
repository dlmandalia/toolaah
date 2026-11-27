# W0 merge queue (record)

U0.0 W0 integrator, 2026-11-27. All 12 W0 PRs were merged one by one as
first-parent merge commits on `main`. This file records that history; it
does not change it.

Source of every value:

```
git log --first-parent --merges --format='%h %p %ad %s' --date=iso origin/main
```

run at `origin/main` = `7dbe286` (2026-11-27). "base sha" is the merge
commit's first parent (the `main` it merged onto). Times are +0530.
`depends_on` comes from `build-start/issues/U0.*.md` (U0.12 from
`factory/jobs/052-u0-12-m00-sql/issue.md`, which has no `build-start` file).

| # | id | PR | merge commit | merge time | base sha | depends_on | state |
|---|---|---|---|---|---|---|---|
| 1 | U0.6 | #128 | `9e254b1` | 2026-11-27 13:08:37 | `e6d438a` | none | merged |
| 2 | U0.1 | #127 | `8bb049d` | 2026-11-27 14:42:20 | `9e254b1` | none | merged |
| 3 | U0.4 | #129 | `c1e4111` | 2026-11-27 14:42:28 | `8bb049d` | none | merged |
| 4 | U0.9 | #130 | `b39b140` | 2026-11-27 14:42:36 | `c1e4111` | none | merged |
| 5 | U0.8 | #133 | `4a48731` | 2026-11-27 15:32:24 | `0a026f7` | none | merged |
| 6 | U0.3 | #134 | `f4c6e6c` | 2026-11-27 15:34:53 | `4a48731` | U0.1 | merged |
| 7 | U0.5 | #136 | `8f6564e` | 2026-11-27 15:37:00 | `f4c6e6c` | U0.4 | merged |
| 8 | U0.11 | #135 | `85d7417` | 2026-11-27 15:38:49 | `8f6564e` | U0.1 | merged |
| 9 | U0.2 | #137 | `e19ea85` | 2026-11-27 15:40:37 | `85d7417` | U0.1 | merged |
| 10 | U0.7 | #192 | `9f8935e` | 2026-11-27 16:33:20 | `e19ea85` | U0.1, U0.2, U0.3 | merged |
| 11 | U0.10 | #194 | `88da58d` | 2026-11-27 18:20:36 | `3250038` | U0.1 to U0.9 | merged |
| 12 | U0.12 | #213 | `8e37eeb` | 2026-11-27 20:08:18 | `88da58d` | U0.4 | merged |

Dependency order: no issue merged before one of its `depends_on`. Every
dependency in the table has a lower row number than the issue that needs it
(U0.3, U0.11 and U0.2 after U0.1 in row 2; U0.5 and U0.12 after U0.4 in row 3;
U0.7 after U0.2 in row 9; U0.10 after U0.7 in row 10, the last of U0.1 to U0.9).

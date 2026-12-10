# CR-092 gate timing

Both runs: `bash factory/checks.sh` in the same scratch worktree (c2dc5a64 = origin/main 90b132b6 plus
the two CR-092 commits), warm `CARGO_TARGET_DIR`, the same throwaway PG16 (single primary, no standby,
`fsync=off synchronous_commit=off full_page_writes=off max_connections=300`, like the gate's PG), run
back to back on 2026-12-10 on WSL2 (16 logical CPUs). Each includes the UI step (`npm ci`, `npm test`,
`npm run build`), which the patch does not change.

| Run | checks.sh | Start (UTC) | 1-min load at start | Wall time | Exit |
|---|---|---|---|---|---|
| before | origin/main (unpatched) | 13:28:12 | 2.82 | 75 s | 0 |
| after | `checks.sh.patch` applied (`green.log`) | 13:38:11 | 1.92 | 174 s | 0 |

**Added gate time: +99 s** (warm, low load).

Where it goes:

- `cargo test --workspace` now runs every pg test once (the URL and `TOOLAAH_REQUIRE_PG=1` are
  exported before it, and toolaah-core-bin's default `postgres` feature unifies the pg suites on).
- The new loop runs `cargo test -p <crate> --features postgres` for the 16 crates, so the pg suites run
  a second time, plus their per-crate builds (feature sets differ from the workspace build).

Under load the cost grows: the same patched gate took 433 s at a 1-min load of 8 to 11 and 2308 s at a
load of 17 to 30 (other factory jobs). In that last run two toolaah-do pg tests failed with sqlx
`PoolTimedOut`, and the unpatched gate failed `cr_101_bind_compose::check::check_compose_rules_still_green`
(healthcheck script timeouts) in two runs at loads of 17 to 56; neither is caused by the patch.

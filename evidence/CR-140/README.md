# CR-140 evidence: SSE hub replay and edge timeout classes (D-620)

- **Date:** 2026-12-13, 22:52-22:57 UTC
- **Host:** WSL2 (Linux 6.6.87.2-microsoft-standard-WSL2, x86_64, Ubuntu 24.04.4). WSL2 counts as
  the Windows host; `windows.log` is the same script launched from Windows PowerShell
  (`wsl -- bash -l run.sh windows`), since the Windows host has no Rust toolchain.
- **Branch:** `factory/379-cr-140-d-620`, checkout `af423db0` on base `origin/main` `0ed55e97`

`bash evidence/CR-140/run.sh <os> 2>&1 | tee evidence/CR-140/<os>.log` ran the new hub tests
(`cargo test -p toolaah-core-bin --lib sse_hub`: seq, replay, depth 8, the 1024-topic bound, the
trait and `AppState` pass-through, the 32-client cap), the unchanged
`cargo test -p toolaah-core-bin --test workers sse_hub`, the edge deadline classes and the updated
NFR-2 read deadline (`cargo test -p toolaah-api --test edge_read`: read 5 s, save 1.5 s, `wa_in`
1 s, `poll` 30 s, `sse` none with a stream still delivering after a 30 s+ advance) and
`cargo test -p toolaah-api --test trades`; every command ends `test result: ok` and the run ends
`result: PASS` on both hosts. The script also lists the changed paths. Owned-path note: the issue's
meta names `crates/toolaah-core-bin/src/sse_hub.rs`, which does not exist; the hub is
`crates/toolaah-core-bin/src/workers/sse_hub.rs`, and that is the file changed (no new
`src/sse_hub.rs` was made). Red checks (not committed): with the replay loop in
`Hub::subscribe_after` disabled, 5 of the 8 hub tests failed (replay held-then-live, last 8 only,
topic bound, trait subscribe, `AppState` subscribe); with `READ_DEADLINE` set back to 3000 ms,
`classes::edge_read_deadline_class_read_is_5s` and `nfr_2::edge_read_at_nfr_2_a` failed. No
database or secret is read, and no log holds a secret value. Gaps outside this CR are in
`defects.md`.

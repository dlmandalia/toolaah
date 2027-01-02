# CR-219 evidence: LF checkouts for linted sources and a real 413 on Windows

Issue #1016, PR #1025, branch `factory/470-cr-219-windows-lf`.

## Logs

| File | What | Exit |
|---|---|---|
| `root-cause-windows.log` | Windows, before the edge fix (8fd5f14c): `pending_delivery_route` with the new `request()` error report | 101 |
| `windows-local-fix-CR-219.log` | Windows, with the edge fix (98dea4c8): `pending_delivery_route` 30 runs, `toolaah-api` `edge` unit tests | 0 |
| `windows-CR-219.log` | CI `rust (windows-latest)`, run 53230239319, job 164841392756, head 641dd33f (round 2) | 1 (see Blocker) |
| `windows-ci-prefix-CR-219.log` | CI `rust (windows-latest)`, run 53184109333 attempt 2, job 164703709230, head 8fd5f14c | 1 (see Blocker) |
| `windows-healthcheck-blocker.log` | Windows, `toolaah-core-bin` lib `healthcheck` tests before the round-2 test fix | 101 |
| `windows-healthcheck-CR-219.log` | Windows, the same `healthcheck` tests after the round-2 fix to `healthcheck_refused_fails` | 0 |
| `windows-e2e-refused-blocker.log` | Windows, `toolaah-e2e` `notes::tests::refused_connection_is_connect_error` and `stack::tests::stack_errors_typed_zero_writes` at 641dd33f | 101 |
| `linux-CR-219.log` | Linux `cargo test --workspace --locked`, clean clone at 98dea4c8 | 0 |
| `linux-pg-CR-219.log` | Linux `pending_delivery_route --features postgres` on a fresh throwaway `postgres:16` | 0 |
| `crlf-clone.log` | Linux `core.autocrlf=true` clone of the branch: `commit.rs` is `w/lf`, `commit_lock_lint` passes | 0 |
| `crlf-clone-workspace-linux.log` | Linux `core.autocrlf=true` clone at 641dd33f: whole `cargo test --workspace --locked --no-fail-fast` | 0 |
| `crlf-clone-control-linux.log` | Same on `origin/main` e6b814b3: `commit.rs` is `w/crlf`, the five `commit_lock_lint_fail_*` fail | 101 |
| `checks-linux.log` | `factory/checks.sh` from the worktree | see file |

The Windows runs in `root-cause-windows.log`, `windows-local-fix-CR-219.log`,
`windows-healthcheck-blocker.log`, `windows-healthcheck-CR-219.log` and
`windows-e2e-refused-blocker.log` are test binaries built on WSL2 with
`cargo test --no-run --target x86_64-pc-windows-gnu` (the Windows host has no MSVC linker) and
run on the Windows 11 host (`Microsoft Windows [Version 10.0.26300.10253]`), so the sockets are
real Winsock sockets. The `pg::` tests are skipped there with `--skip pg::` because a
cross-built binary carries the Linux `CARGO_MANIFEST_DIR` and cannot find `contracts/sql`.

## 1. Line endings

**Cause.** The windows-latest runner's git has `core.autocrlf=true`, so `commit.rs` arrives as
CRLF. `commit_lock_lint/lint.rs` embeds it with `include_str!` and `static_lint.rs` edits it through
anchors that end in `\n`, so they are not found ("fixture anchor ... must occur once in commit.rs").
The same failure reproduces on Linux with a `core.autocrlf=true` clone of `origin/main`
(`crlf-clone-control-linux.log`).

**Fix.** A root `.gitattributes` with `*.rs`, `*.sql` and `contracts/sql/lock_order.txt` as
`text eol=lf`. With it a `core.autocrlf=true` clone has `commit.rs` and `lock_order.txt` as `w/lf`
while `README.md` stays `w/crlf`, and all five `commit_lock_lint_fail_*` pass (`crlf-clone.log`;
on CI too, `windows-CR-219.log`). Every indexed `*.rs` and `*.sql` file is already `i/lf`, so
`git add --renormalize .` stages nothing. The nine per-directory `.gitattributes` files, binaries,
`*.ps1`, `*.md` and logs get no new rule.

**Round 2: more files that CRLF breaks.** Once CI got past `healthcheck_refused_fails`, it reached
`wire_wa_media::cr177_stub_fixtures_read_by_m28`, which failed with `Corrupt`. Git guesses that
`toolaah-gowa-stub/fixtures/media/packing_list.pdf` is text (`i/lf`, it has no NUL byte), so
autocrlf rewrote it and broke its byte offsets. `cargo test` stops at the first failing target, so
the whole workspace was then run with `--no-fail-fast` in a Linux `core.autocrlf=true` clone. That
also showed 15 `toolaah-e2e` failures: bash rejects the `\r` in CRLF `*.sh` scripts
(`set: pipefail: invalid option name`). In two more, `deploy/pg/test.sh` and
`deploy/images/test.sh` build a CRLF copy of a real input with `sed 's/$/\r/'`, which gives
`\r\r\n` when the input is already CRLF. The root file now also has:

- `*.sh text eol=lf`: all 228 tracked `*.sh` files are already `i/lf`.
- `deploy/compose.yaml`, `deploy/pg/postgresql.conf`, `deploy/pg/pg_hba.conf` and
  `deploy/images/test-fixtures/pinned.Dockerfile` as `text eol=lf`: the four sources of those
  `sed` copies. `deploy/healthchecks/test.sh` strips `\r` before its own copy, and that directory
  is LF already.
- `*.pdf -text`: it keeps the one PDF byte-exact and does not mark a binary as text.

`git add --renormalize .` in a clean clone still stages nothing. In the CRLF clone the whole
workspace passes (`crlf-clone-workspace-linux.log`, 317 `test result: ok`, 0 failed). On CI
run 53230239319, `cr177_stub_fixtures_read_by_m28` and `s06_diff_scope` are `ok`.

**Inventory.** Tracked test sources that read files as text:

```
$ git grep -lE 'include_str!|read_to_string' -- 'crates/*/tests/**' 'tests/**' | wc -l
121
$ git grep -nE 'include_str!|read_to_string' -- 'crates/*/tests/**' 'tests/**' | wc -l
174
$ git grep -hoE '(include_str!\("[^"]+"\)|read_to_string\([^;]*\.(rs|sql|txt|json|typ|csv|md|toml|jsonl)"|"[^"]*\.(rs|sql)")' \
    -- 'crates/*/tests/**' 'tests/**' | grep -oE '\.(rs|sql|txt|json|typ|csv|md|toml|jsonl)"' | sort | uniq -c | sort -rn
    185 .rs"
    176 .sql"
      9 .json"
      8 .txt"
      2 .md"
      2 .csv"
      1 .typ"
      1 .toml"
      1 .jsonl"
```

| Type | Read by | Matched on lines or `\n` anchors? | Rule |
|---|---|---|---|
| `*.rs` | static lints (`commit_lock_lint`, `delivery_net_lint`, `lint_lock_order`, `handoff/lint`, `invoice/lint`, `wire_outbound`, `extra_short`, `notes/calc`, ...) through `include_str!` and `read_to_string` | yes | `*.rs text eol=lf` |
| `*.sql` | migration runners and SQL scans (`contracts/sql/NNNN_*.sql`, `pending_delivery/sql.rs`, `pending_delivery_g7/scan.rs`, ...) | yes, some scans | `*.sql text eol=lf` |
| `contracts/sql/lock_order.txt` | `carry_settle_ask/paths.rs`, `delivery_net/paths.rs`, `net_ask/paths.rs`, `do/pg/cr082.rs`, `invoice_g7_races`, `net_invoice_link`, `handoff/lock_order.rs`, `create/in_tx_order.rs` | line list | `contracts/sql/lock_order.txt text eol=lf` |
| `*.json` (`contracts/fixtures/**`, `golden/**`, sheet tags) | `serde_json` | no, parsed | none |
| `fixtures/do.typ` | rendered by typst | no | none |
| `bookings.csv` | CSV import (one test appends a row) | no, parsed | none |
| `summary.json`, `report.md`, `site.toml`, `wa_intent.keys.jsonl`, `docker.calls` | files the test run writes itself | not checked out | none |
| `latency/ai/fixtures/README.md` | `contains()` of single-line needles | no | none |

## 2. The lost 413

**What the OS reported** (`root-cause-windows.log`):

```
no status line from /v1/reports/pending-delivery: body write Ok(()), response read
Err(Os { code: 10053, kind: ConnectionAborted, message: "An established connection was aborted
by the software in your host machine." }), 0 bytes read: ""
```

**Diagnosis: the server side.** The client's write of all `512 * 1024 + 1` bytes succeeded
(the kernel accepted them), so the client did nothing wrong. `body_cap` answered 413 as soon as it
saw `Content-Length` > `BODY_LIMIT`, without reading the body. hyper then drains at most one read
of the unread body (`poll_drain_or_close_read`) and closes the socket. Closing a TCP socket with
unread bytes in its receive buffer sends an RST instead of a FIN. Winsock, on receiving the RST,
throws away the data still in the client's receive buffer, the 413 included, and `recv` fails
with `WSAECONNABORTED` (10053), so 0 bytes are read. Linux hands the buffered response to the
reader before it reports the reset, which is why the test passed on Linux. Any HTTP client on
Windows that sends the whole body before reading, not only this test helper, loses the 413 the
same way, so the fix belongs on the server.

**Fix** (`crates/toolaah-api/src/edge/mod.rs`). On a rejected body `body_cap` now reads and drops
up to `DRAIN_LIMIT` (`= BODY_LIMIT`, checked at compile time to be no larger) more bytes before it
answers 413, for both the declared (`Content-Length`) and the streamed (no length) case. The drain
runs inside `DeadlineLayer`, so the route deadline also bounds it. No inner layer or handler runs
for a rejected body. Under-cap bodies are buffered up to `BODY_LIMIT` and handed on as before,
and a body read error is still 413. `BODY_LIMIT`, the deadlines and `MAX_IN_FLIGHT` are unchanged.
With the fix the Windows run passes 30 of 30 (`windows-local-fix-CR-219.log`).

The unit tests in `edge/mod.rs` were written first and failed before the change (declared
oversized: 0 bytes pulled, want 524289; streamed: 589824 pulled, want 786432). They cover the 413
problem body (1004, `application/problem+json`) for a declared and a streamed oversized body,
the `DRAIN_LIMIT` bound, and an under-cap body reaching the handler intact.

**Test helper.** `request()` in `pending_delivery_route.rs` no longer turns a missing status line
into status 0: it panics with the body write result, the response read result and the bytes read.
`pending_delivery_route_body_cap_is_413` still sends `512 * 1024 + 1` bytes and now also asserts
`application/problem+json` and `code_num` 1004.

## Round 2: `healthcheck_refused_fails` (ruling 2027-01-02 06:14)

The ruling added `crates/toolaah-core-bin/src/healthcheck.rs` to the owned paths, for that unit
test only. Windows reports a refused loopback connect after about 2 s, while the test used the 1 s
probe. The test now probes the closed port with `Duration::from_secs(5)` and requires exactly
`Err("connection refused")`. It then probes the same port with the production `TIMEOUT` and requires
a failure that is `connection refused` or `timed out`, returned within 5 s. It has no cfg, ignore,
retry or skip. The production code, including `TIMEOUT = 1 s`, is unchanged. It passes on the
Windows host (`windows-healthcheck-CR-219.log`) and on CI run 53230239319.

## Blocker: two `tests/e2e` refused-connect tests on Windows (protected, not owned)

CI run 53230239319 (`windows-CR-219.log`) now gets through `toolaah-core-bin`:
`healthcheck_refused_fails`, `pending_delivery_route_body_cap_is_413`, `commit_lock_lint_fail_a..e`
and `cr_206e_switch_back::tests_static::s06_diff_scope` are all `ok`. It then fails in `toolaah-e2e --lib`:

```
test notes::tests::refused_connection_is_connect_error ... FAILED   (tests/e2e/notes/tests.rs:165: Timeout)
test stack::tests::stack_errors_typed_zero_writes ... FAILED        (tests/e2e/stack/tests.rs:180: left: Timeout, right: Connect(ConnectionRefused))
test result: FAILED. 334 passed; 2 failed; 129 ignored
```

These have the same cause as `healthcheck_refused_fails`. Each connects to a just-closed loopback
port with a timeout shorter than the ~2 s Windows takes to report the refusal (`SHORT` = 300 ms in
`notes`; a 1000 ms policy in `stack`). The Windows host shows the same result
(`windows-e2e-refused-blocker.log`, both fail in 2.04 s). Both files are under `tests/**`, which
is protected and outside this job's owned paths, so `rust (windows-latest)` cannot go green from
this branch. Round 1's CI never reached `toolaah-e2e`, because it stopped at `healthcheck_refused_fails`.

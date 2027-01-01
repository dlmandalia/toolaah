# CR-219 evidence: LF checkouts for linted sources and a real 413 on Windows

Issue #1016, PR #1025, branch `factory/470-cr-219-windows-lf`.

## Logs

| File | What | Exit |
|---|---|---|
| `root-cause-windows.log` | Windows, before the edge fix (8fd5f14c): `pending_delivery_route` with the new `request()` error report | 101 |
| `windows-local-fix-CR-219.log` | Windows, with the edge fix (98dea4c8): `pending_delivery_route` 30 runs, `toolaah-api` `edge` unit tests | 0 |
| `windows-CR-219.log` | CI `rust (windows-latest)`, run 53190104635, job 164713252447, head 98dea4c8 | 1 (see Blocker) |
| `windows-ci-prefix-CR-219.log` | CI `rust (windows-latest)`, run 53184109333 attempt 2, job 164703709230, head 8fd5f14c | 1 (see Blocker) |
| `windows-healthcheck-blocker.log` | Windows, `toolaah-core-bin` lib `healthcheck` tests (CR-214 code, not owned here) | 101 |
| `linux-CR-219.log` | Linux `cargo test --workspace --locked`, clean clone at 98dea4c8 | 0 |
| `linux-pg-CR-219.log` | Linux `pending_delivery_route --features postgres` on a fresh throwaway `postgres:16` | 0 |
| `crlf-clone.log` | Linux `core.autocrlf=true` clone of the branch: `commit.rs` is `w/lf`, `commit_lock_lint` passes | 0 |
| `crlf-clone-control-linux.log` | Same on `origin/main` e6b814b3: `commit.rs` is `w/crlf`, the five `commit_lock_lint_fail_*` fail | 101 |
| `checks-linux.log` | `factory/checks.sh` from the worktree | see file |

The Windows runs in `root-cause-windows.log`, `windows-local-fix-CR-219.log` and
`windows-healthcheck-blocker.log` are test binaries built on WSL2 with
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

## Blocker: `healthcheck_refused_fails` on Windows (outside the owned paths)

CI's `cargo test --workspace --locked` on windows-latest stops in `toolaah-core-bin --lib`, before
it reaches `pending_delivery_route` or `s06_diff_scope`:

```
test healthcheck::tests::healthcheck_refused_fails ... FAILED
  left: Err("timed out")
 right: Err("connection refused")
```

It fails on both PR runs (before and after the edge fix) and locally on Windows
(`windows-healthcheck-blocker.log`). The test connects to a just-closed loopback port with a 1 s
`TIMEOUT`. Windows retries a TCP connect that gets a reset (about 2 s on loopback) before it
reports `ConnectionRefused`, so the probe reports `timed out` first. The test is CR-214 code in
`crates/toolaah-core-bin/src/healthcheck.rs`, which this job does not own, so `rust (windows-latest)`
cannot go green from this branch alone.

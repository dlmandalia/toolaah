# CR-225 evidence: Windows-only refused-connect timeout in two e2e tests (holdout lane)

The two `tests/**` changes come from the holdout lane under ADR-024 and the ADR-052 addendum (Lakshmana ruling,
2027-01-02), commit `eb7bca15`. On `cfg(windows)`, `notes::tests::refused_connection_is_connect_error` uses a
5 s timeout and part (a) of `stack::tests::stack_errors_typed_zero_writes` uses `policy(2, 5000)`. On other
platforms they still use `SHORT` (300 ms) and `policy(2, 1000)`. No assertion, constant, helper or other test changed.

Local runs used the WSL2 host (`Linux 6.6.87.2-microsoft-standard-WSL2`) from the job worktree on branch
`factory/475-cr-225-holdout-lane`. Each log names its commit in its first line.

| Log | Command | Commit | What it shows |
|---|---|---|---|
| `linux-e2e.log` | `cargo test -p toolaah-e2e --lib --locked -- notes:: stack::` (Linux/WSL2) | `eb7bca15` | `test notes::tests::refused_connection_is_connect_error ... ok`, `test stack::tests::stack_errors_typed_zero_writes ... ok`, `test result: ok. 68 passed; 0 failed; 13 ignored`, exit 0. The spec's form `... --locked notes:: stack::` is rejected by cargo (`unexpected argument 'stack::'`), so the two filters go after `--`. |
| `windows-red-ci.log` | excerpt of `rust (windows-latest)`, run 53230239319 (PR #1025) | `641dd33f` (these two files are identical to `origin/main` `cb627f16`) | **Red before the change:** both tests `FAILED`. `notes/tests.rs:165` panics with `Timeout`, and `stack/tests.rs:180` with `left: Timeout`. |
| `windows-pr-ci.log` | excerpt of `rust (windows-latest)` on this PR, run 53287008631, `cargo test --workspace --locked` | `eb7bca15` | **Not a green for CR-225.** The step stops in `toolaah-alloc --test commit_lock_lint` (5 failed, see below) before `toolaah-e2e` runs. CI has no `--no-fail-fast`, so the two tests never run. |
| `windows-native-attempt.log` | native Windows `cargo test -p toolaah-e2e --lib --locked -- notes:: stack::` | `cb627f16` | **No native Windows run was possible.** The default msvc toolchain finds no `link.exe` (no Visual Studio Build Tools on this host). The installed `stable-x86_64-pc-windows-gnu` (1.100.1) fails in its self-contained `dlltool` (no assembler). I installed nothing on the host. |

## Windows acceptance (AC 7) is not met
No log here shows the two tests passing on Windows.

**Windows-only failure that blocks it (not fixed here):** `toolaah-alloc`
`tests/commit_lock_lint` `static_lint::commit_lock_lint_fail_{a,b,c,d,e}_*` fail on `windows-latest` with
"fixture anchor `...\n` must occur once in commit.rs, left: 0, right: 1". They pass on Linux in the same run. They
also fail on `origin/main` itself (`ci` run 53276998257 at `cb627f16`, `rust (windows-latest)` failure). The likely
cause is line endings. `origin/main` has no `.gitattributes`, so the Windows checkout gives `commit.rs` CRLF and the
`\n`-terminated anchors miss. #1016's head `641dd33f` adds a `.gitattributes` with `*.rs text eol=lf` for exactly this case ("static tests ... match on `\n`-terminated anchors"), and in its run 53230239319 these
tests pass and the run reaches `toolaah-e2e`. This failure comes before `toolaah-e2e` in cargo's order, not after.
It is outside this job's owned paths, so I report it and do not fix it (issue #1034, spec Out of scope).

Other Windows-only failures after `toolaah-e2e` are unknown, because no Windows run reached `toolaah-e2e` at `eb7bca15`.

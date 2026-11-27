# NFR-timed acceptance tests: quiet serialized slot

Ruling 28-11-2026 02:08 IST (Dipen): do not loosen timing budgets (AT-NFR-21-a stays at 200ms). Every NFR-timed AT runs in a quiet slot, single-threaded, with no cargo build in parallel.

## What counts as NFR-timed
A test run is NFR-timed if it matches any of:
- Rust test tag / name: `nfr_timed`, `nfr-timed`, `nfr_perf`, `nfr-perf`
- Acceptance name filter: `AT-NFR-` when the case has a timing budget (`timeout`, latency, p99, milliseconds)

Non-timing NFR checks (e.g. compose volume rules) are not required to take the lock.

## Lock
- File: `$HOME/.toolaah-factory/perf.lock` (ext4; `FACTORY_PERF_LOCK` overrides). Same directory as `merge.lock` / `run.lock`.
- NFR-timed run: exclusive `flock -x` via `factory/bin/run-nfr-timed`.
- cargo (build, test, check, clippy): shared `flock -s` via the `cargo` shim, so a new cargo waits while an NFR-timed run holds the exclusive lock, and an NFR-timed run waits for in-flight shimed cargo to finish.
- Test threads: `RUST_TEST_THREADS=1` and `cargo test -- --test-threads=1`.

## How to run
```
factory/bin/run-nfr-timed -- ./deploy/healthchecks/test.sh
factory/bin/run-nfr-timed -- cargo test --test healthchecks AT-NFR-
```
`run-nfr-timed` waits for a quiet slot (no `rustc`) before taking the exclusive lock, so in-flight cargo started without the shim is not killed and is not raced. Budgets are never relaxed.

## Factory wiring
- `factory/checks.sh` wraps cargo in the shared lock; a `cargo test` whose filter is NFR-timed goes through `run-nfr-timed`.
- kitchen `scripts/run.sh` prepends `$HOME/.toolaah-factory/bin` (cargo shim) to runner PATH and installs the shim from `factory/bin/`.

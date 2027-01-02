//! CR-214 (issue #1006): holdout tests for the PC-only clean-state boot:
//! non-root Postgres, the mounted Postgres config, real healthchecks
//! (core `--healthcheck`), DB admin through `db-run.sh` and the one PC-only
//! `pg_hba` rule, the `toolaah-secrets-init` service, and the #1000 site
//! folder.
//!
//! Written by the holdout-writer role (ADR-009, ADR-024) from the issue and
//! the job spec only. No product crate is linked and no product script or
//! source file is read as a reference: scripts and binaries are only run,
//! and repo files are parsed or grepped for what the spec requires.
//!
//! Groups:
//! - `s*` (tests_static): python3 + PyYAML (to read Compose), git and bash.
//!   Not ignored. They run the repo's own static checkers too.
//! - `c*` (tests_probe): builds `toolaah-core-bin` into its own target dir
//!   and runs `--healthcheck` inside `unshare -rn` (a private loopback), so
//!   port 8080 on the host is never used. `#[ignore]`d (slow build).
//! - `d*` (tests_docker): real Docker, `#[ignore]`d. They fail, never skip,
//!   without Docker or the pinned images. d02 boots a fresh isolated stack
//!   from a throwaway clone as project `hc214-<pid>-<token>`, core on a
//!   loopback port chosen at run time, and removes it on drop, by exact
//!   project label.
//!
//! Run: `cargo test -p toolaah-e2e --lib cr_214 -- --include-ignored --test-threads 1`

#[cfg(all(test, unix))]
mod support;

#[cfg(all(test, unix))]
mod tests_static;

#[cfg(all(test, unix))]
mod tests_probe;

#[cfg(all(test, unix))]
mod stack;

#[cfg(all(test, unix))]
pub(crate) mod tests_docker;

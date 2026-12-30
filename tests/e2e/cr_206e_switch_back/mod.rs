//! CR-206e (issue #995): holdout tests for `ops/pc-deploy/switch-back.sh`,
//! its self-test and evidence, and the PC-only `packaging/ROLLBACK.md` and
//! `packaging/CHECKLIST.md` (checks `switch_back_keeps_volume`,
//! `checklist_present`).
//!
//! Written by the holdout-writer role (ADR-009, ADR-024) from the issue and
//! the job spec only. No product crate is linked and no product script is
//! read as a reference: the scripts are only run and grepped.
//!
//! Groups:
//! - `s0*` (tests_static): std only, run everywhere.
//! - `c0*` (tests_cli): bash plus a recording fake `docker` on PATH, unix.
//! - `d0*` (tests_docker): real Docker, `#[ignore]`d, unix. They fail (never
//!   skip) without Docker. Each test owns Compose project
//!   `hc206e-<case>-<pid>-<n>`, publishes no host port, and tears itself
//!   down on drop, by exact name.
//!
//! Run: `cargo test -p toolaah-e2e --lib cr_206e -- --include-ignored`

#[cfg(test)]
mod support;

#[cfg(test)]
mod tests_static;

#[cfg(all(test, unix))]
mod tests_cli;

#[cfg(all(test, unix))]
mod stack;

#[cfg(all(test, unix))]
mod tests_docker;

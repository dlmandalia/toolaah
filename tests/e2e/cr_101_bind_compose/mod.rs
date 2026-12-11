//! CR-101 (issue #693): holdout tests for the loopback-only compose publish,
//! the pinned compose subnet, the scram-only `pg_hba.conf`, and the static
//! check `deploy/pg/bind-check.sh` (Agastya S-01).
//!
//! Written by the holdout-writer role (ADR-009, ADR-024) from the issue and
//! the job spec only. No product crate is linked: the product here is three
//! deploy config files, one bash check with its `test.sh`, and docs.
//!
//! Groups:
//! - `real_*`: static reads of `deploy/compose.yaml`, `deploy/pg/*.conf` and
//!   the docs. Std only, no process, run everywhere.
//! - `check_*`: run `bash deploy/pg/bind-check.sh` on temp copies of the real
//!   files, one mutation at a time. Each run uses a fresh empty working
//!   directory and a watched `TMPDIR`, and the test fails if either gains a
//!   file. Ignored on Windows, where the check is run through `wsl bash`
//!   (evidence/CR-101/windows.log).
//!
//! Run: `cargo test -p toolaah-e2e --lib cr_101`

#[cfg(test)]
mod support;

#[cfg(test)]
mod real_files;

#[cfg(test)]
mod check;

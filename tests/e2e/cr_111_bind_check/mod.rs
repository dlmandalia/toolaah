//! CR-111 (issue #735): holdout tests for the two new reject rules in
//! `deploy/pg/bind-check.sh`: `include` / `include_if_exists` /
//! `include_dir` in `postgresql.conf`, and `listen_addresses` set on a
//! compose service `command:` (CR-101 follow-up).
//!
//! Written by the holdout-writer role (ADR-009, ADR-024) from the issue and
//! the job spec only. No product crate is linked: the product here is one
//! bash check, its `test.sh`, six fixtures, the README and evidence logs.
//!
//! Groups:
//! - `include_*` / `command_*`: run `bash deploy/pg/bind-check.sh` on temp
//!   copies of the real three files with one mutation each, from a fresh
//!   empty working directory and `TMPDIR` (the check writes nothing).
//! - `fixture_*` / `test_sh_*`: the six required fixtures and `test.sh`.
//! - `docs_*` / `evidence_*`: README rule list and the committed logs.
//!
//! Process-running tests are ignored on Windows, where the check runs
//! through `wsl bash` (evidence/CR-111/windows.log).
//!
//! Run: `cargo test -p toolaah-e2e --lib cr_111`

#[cfg(test)]
mod support;

#[cfg(test)]
mod include;

#[cfg(test)]
mod command;

#[cfg(test)]
mod deliverables;

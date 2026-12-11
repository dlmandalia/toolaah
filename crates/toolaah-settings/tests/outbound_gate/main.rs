//! U2.41 M04 `outbound_gate` tests: typed send-gate, payable wording, product list, LKS allowlist and
//! trading-day-end settings over an in-memory `Settings` fake (FR-133, FR-134, FR-135; AT-FR-133-a,
//! AT-FR-134-a, AT-FR-135-a; 04-lld/06-delta-v032-data.md §3; ADR-021).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); helpers returning it
// trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod allowlist;
mod gate;
mod products;
mod trading_day_end;
mod wording;

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use toolaah_ports::{Error, ErrorCode, Setting, Settings, Source, WriteCtx};
use toolaah_types::Version;

/// Tests return `Err(reason)` instead of unwrapping (clippy denies unwrap/expect/panic).
pub type TestResult = Result<(), String>;

/// Runs a future that never waits; every fake future is ready on the first poll.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
}

pub fn v(n: i32) -> Version {
    Version::new(n)
}

pub fn ctx() -> WriteCtx {
    WriteCtx::new(Source::Ui, "ui")
}

#[derive(Default)]
pub struct FakeState {
    /// Current `(ver, value)` per key; a `set` replaces it with `ver + 1`.
    pub rows: HashMap<String, (Version, String)>,
    /// Every `get` key, in order.
    pub gets: Vec<String>,
    /// Every `set` as `(key, value)`, in order.
    pub sets: Vec<(String, String)>,
    /// Returned by every `get` when set.
    pub fail_get: Option<Error>,
}

/// In-memory `Settings`: `set` checks `expected` against the current version (0 when missing),
/// bumps `ver` by one and counts the call.
#[derive(Clone, Default)]
pub struct FakeSettings {
    pub state: Arc<Mutex<FakeState>>,
}

impl FakeSettings {
    fn with<T>(&self, f: impl FnOnce(&mut FakeState) -> T) -> Result<T, String> {
        let mut s = self.state.lock().map_err(|e| format!("lock: {e}"))?;
        Ok(f(&mut s))
    }

    /// Stores `value` (JSON text) at version `ver`, as an edit outside the module would.
    pub fn put(&self, key: &str, ver: i32, value: &str) -> TestResult {
        self.with(|s| {
            s.rows.insert(key.to_owned(), (v(ver), value.to_owned()));
        })
    }

    pub fn fail_get(&self, err: Error) -> TestResult {
        self.with(|s| s.fail_get = Some(err))
    }

    pub fn sets(&self) -> Result<Vec<(String, String)>, String> {
        self.with(|s| s.sets.clone())
    }

    pub fn gets(&self) -> Result<Vec<String>, String> {
        self.with(|s| s.gets.clone())
    }

    pub fn value(&self, key: &str) -> Result<Option<String>, String> {
        self.with(|s| s.rows.get(key).map(|(_, value)| value.clone()))
    }
}

fn lock_err(e: impl std::fmt::Display) -> Error {
    Error::new(ErrorCode::Internal, format!("lock: {e}"))
}

#[async_trait]
impl Settings for FakeSettings {
    fn get(&self, key: &str) -> Result<Setting, Error> {
        let mut s = self.state.lock().map_err(lock_err)?;
        s.gets.push(key.to_owned());
        if let Some(e) = &s.fail_get {
            return Err(e.clone());
        }
        s.rows
            .get(key)
            .map(|(ver, value)| Setting::new(key, *ver, value.clone()))
            .ok_or_else(|| Error::new(ErrorCode::NotFound, key.to_owned()))
    }

    async fn set(
        &self,
        _ctx: &WriteCtx,
        key: &str,
        expected: Version,
        value: String,
    ) -> Result<Setting, Error> {
        let mut s = self.state.lock().map_err(lock_err)?;
        s.sets.push((key.to_owned(), value.clone()));
        let current = s.rows.get(key).map_or(v(0), |(ver, _)| *ver);
        if expected != current {
            return Err(Error::new(ErrorCode::VersionStale, key.to_owned()));
        }
        let next = current
            .next()
            .map_err(|e| Error::new(ErrorCode::Internal, format!("{e:?}")))?;
        s.rows.insert(key.to_owned(), (next, value.clone()));
        Ok(Setting::new(key, next, value))
    }
}

/// `err` is VALIDATION with a `FieldErr` whose path is `key`.
pub fn check_validation(err: &Error, key: &str) -> TestResult {
    if err.code != ErrorCode::Validation {
        return Err(format!("{key}: code {:?}, want Validation", err.code));
    }
    if !err.fields.iter().any(|f| f.path == key) {
        return Err(format!(
            "{key}: no FieldErr for the key in {:?}",
            err.fields
        ));
    }
    Ok(())
}

pub fn expect_err<T: std::fmt::Debug>(r: Result<T, Error>) -> Result<Error, String> {
    match r {
        Err(err) => Ok(err),
        Ok(got) => Err(format!("expected Err, got {got:?}")),
    }
}

pub fn ok<T>(r: Result<T, Error>) -> Result<T, String> {
    r.map_err(|e| format!("expected Ok, got {e:?}"))
}

/// Checks `got == want`, naming `what` on failure.
pub fn eq<T: PartialEq + std::fmt::Debug>(what: &str, got: T, want: T) -> TestResult {
    if got == want {
        Ok(())
    } else {
        Err(format!("{what}: got {got:?}, want {want:?}"))
    }
}

/// Text of `contracts/sql/0203_outbox_gate.sql` (U2.39). Runtime `CARGO_MANIFEST_DIR`: a shared
/// `CARGO_TARGET_DIR` reuses test binaries built in another worktree (ADR-024 R9).
pub fn sql_0203() -> Result<String, String> {
    let manifest = std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")));
    let path = manifest.join("../../contracts/sql/0203_outbox_gate.sql");
    std::fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))
}

/// The seed line for `key` in the 0203 `insert into setting` values.
pub fn seed_line<'a>(sql: &'a str, key: &str) -> Result<&'a str, String> {
    let needle = format!("('{key}',");
    sql.lines()
        .find(|l| l.trim_start().starts_with(&needle))
        .ok_or_else(|| format!("0203 has no seed for {key}"))
}

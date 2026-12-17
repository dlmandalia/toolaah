//! Stack addresses and repo paths the replay harness uses. Service
//! addresses come from [`crate::stack::SERVICES`] (03-hld-test.md §2), so
//! there is one table of ports.
//!
//! The DB address alone can be overridden (CR-170): `TOOLAAH_REPLAY_DB_ADDR`
//! = an `ip:port` literal (for example the scratch project's Postgres
//! container address), so an isolated run with 55432 unpublished needs no
//! port forwarder. Unset or empty means the `SERVICES` address
//! (`127.0.0.1:55432`); a value that does not parse is an error, never a
//! fallback.

use std::fmt;
use std::net::SocketAddr;
use std::path::PathBuf;

use crate::stack::SERVICES;

/// Compose service names (03-hld-test.md §2).
pub const CORE: &str = "toolaah-core";
pub const AI_ADAPTER: &str = "toolaah-ai-adapter";
pub const BRIDGE: &str = "toolaah-wa-bridge";
pub const STUB: &str = "toolaah-gowa-stub";
pub const POSTGRES: &str = "toolaah-postgres";

/// Host-side DB coordinates from `tests/site/primary.toml`
/// (`db.host_url = "postgres://toolaah_app@127.0.0.1:55432/toolaah_test"`).
pub const DB_USER: &str = "toolaah_app";
pub const DB_NAME: &str = "toolaah_test";
/// Dummy secret written by `tools/test-all.*`, relative to the repo root.
pub const DB_PASSWORD_FILE: &str = "tests/.secrets/pg_app_password";

/// Golden booking corpus (U2.21), relative to the repo root.
pub const GOLDEN_BOOKING_DIR: &str = "tests/golden/booking";
/// Deterministic AI fixtures (03-hld-test.md §3), relative to the repo root.
pub const AI_FIXTURES_DIR: &str = "tests/ai-fixtures";

/// Env var that overrides the DB address ([`db_addr`]).
pub const DB_ADDR_ENV: &str = "TOOLAAH_REPLAY_DB_ADDR";

/// Why the DB address cannot be worked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddrError {
    /// `SERVICES` publishes no address for the primary.
    NoDefault,
    /// The override is not an `ip:port` literal.
    Bad { value: String, err: String },
}

impl fmt::Display for AddrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoDefault => write!(f, "{POSTGRES} has no published host address"),
            Self::Bad { value, err } => {
                write!(f, "{DB_ADDR_ENV}={value:?} is not an ip:port address: {err}")
            }
        }
    }
}

impl std::error::Error for AddrError {}

/// The DB address from an override value: `None` or empty (after trimming)
/// is the `SERVICES` primary address; anything else must parse as a
/// `SocketAddr` (no fallback on a bad value).
pub fn db_addr_from(value: Option<&str>) -> Result<SocketAddr, AddrError> {
    match value.map(str::trim) {
        None | Some("") => host_addr(POSTGRES).ok_or(AddrError::NoDefault),
        Some(v) => v.parse::<SocketAddr>().map_err(|e| AddrError::Bad {
            value: v.to_string(),
            err: e.to_string(),
        }),
    }
}

/// The DB address: [`db_addr_from`] of `TOOLAAH_REPLAY_DB_ADDR`. A value
/// that is not valid Unicode is an error.
pub fn db_addr() -> Result<SocketAddr, AddrError> {
    match std::env::var(DB_ADDR_ENV) {
        Ok(v) => db_addr_from(Some(&v)),
        Err(std::env::VarError::NotPresent) => db_addr_from(None),
        Err(e) => Err(AddrError::Bad {
            value: "<not unicode>".into(),
            err: e.to_string(),
        }),
    }
}

/// Published host address of a compose service, if it has one.
pub fn host_addr(service: &str) -> Option<SocketAddr> {
    SERVICES
        .iter()
        .find(|s| s.name == service)
        .and_then(|s| s.host_addr)
}

/// Health path of a compose service, if it has one.
pub fn health_path(service: &str) -> Option<&'static str> {
    SERVICES
        .iter()
        .find(|s| s.name == service)
        .and_then(|s| s.health_path)
}

/// Repo root: two levels above this crate (`tests/e2e`).
pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

/// Party seed of the golden booking corpus, relative to the repo root.
pub const GOLDEN_SEED_TOML: &str = "tests/golden/booking/seed.toml";

/// `<repo>/tests/golden/booking/seed.toml`.
pub fn golden_seed_toml() -> PathBuf {
    join_rel(GOLDEN_SEED_TOML)
}

/// `<repo>/tests/golden/booking`.
pub fn golden_booking_dir() -> PathBuf {
    join_rel(GOLDEN_BOOKING_DIR)
}

/// `<repo>/tests/ai-fixtures`.
pub fn ai_fixtures_dir() -> PathBuf {
    join_rel(AI_FIXTURES_DIR)
}

/// `<repo>/tests/.secrets/pg_app_password`.
pub fn db_password_file() -> PathBuf {
    join_rel(DB_PASSWORD_FILE)
}

/// Joins a `/`-separated relative path one segment at a time, so the
/// result uses the host separator on Linux and Windows alike (NFR-4).
pub fn join_rel(rel: &str) -> PathBuf {
    rel.split('/')
        .filter(|s| !s.is_empty())
        .fold(repo_root(), |p, seg| p.join(seg))
}

//! Stack addresses and repo paths the replay harness uses. Service
//! addresses come from [`crate::stack::SERVICES`] (03-hld-test.md §2), so
//! there is one table of ports.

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

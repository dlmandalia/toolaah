//! U1.5 M04 `site_config` tests: `FileSiteConfig::load` against `site.toml` fixtures
//! (AT-NFR-23-a, AT-NFR-13-a, AT-NFR-6-a; contracts/schemas/site.schema.json).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1); helpers returning it
// trip result_large_err, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod at_nfr_13;
mod at_nfr_23;
mod at_nfr_6;
mod errors;
mod port;
mod valid;

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::SystemTime;

use toolaah_ports::{Error, ErrorCode, Site, SiteConfig};
use toolaah_settings::site_config::FileSiteConfig;

/// Tests return `Err(reason)` instead of unwrapping (clippy denies unwrap/expect/panic).
pub type TestResult = Result<(), String>;

/// Only the required keys. It ends inside `[db]`, so appending a line adds a `db` key and
/// prepending a line adds a top-level key.
pub const MINIMAL: &str = r#"role = "primary"
site = "hq"

[db]
url = "postgres://app@db:5432/toolaah"
password_file = "/run/secrets/db_password"
mon_password_file = "/run/secrets/db_mon_password"
sync_mode = "vps"
"#;

/// Every optional table and key in contracts/schemas/site.schema.json.
pub const FULL: &str = r#"role = "standby"
site = "vps"

[http]
port = 8080

[db]
url = "postgres://app@db:5432/toolaah"
password_file = "/run/secrets/db_password"
mon_password_file = "/run/secrets/db_mon_password"
sync_mode = "vps"
lock_timeout_ms = 1000
sync_standbys = ["vps", "hq2"]

[db.pool]
writes = 8
reads = 6
outbox = 2

[ai_adapter]
url = "http://ai-adapter:8090"

[tailnet]
host = "toolaah-vps"

[limits]
concurrency = 64
body_bytes = 524288
file_bytes = 10485760
chunk_bytes = 65536

[paths]

[wa]
core_url = "http://core:8080"
token_file = "/run/secrets/core_bridge_token"
gowa_url = "http://gowa:3000"
queue_dir = "/var/lib/toolaah/waqueue"
outbound_enabled = false
"#;

/// A complete `[wa]` table (CR-209) without `outbound_enabled`, to append to `MINIMAL`.
pub const WA: &str = r#"[wa]
core_url = "http://core:8080"
token_file = "/run/secrets/core_bridge_token"
gowa_url = "http://gowa:3000"
queue_dir = "/var/lib/toolaah/waqueue"
"#;

/// File names, sizes and modified times in a fixture directory.
pub type Snapshot = Vec<(String, u64, Option<SystemTime>)>;

/// A fresh directory under the system temp dir, removed on drop.
pub struct Fixture {
    dir: PathBuf,
}

impl Fixture {
    pub fn new(tag: &str) -> Result<Fixture, String> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("toolaah-u15-{tag}-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        Ok(Fixture { dir })
    }

    /// Path of `name` in the fixture, as the `&str` the port takes.
    pub fn path(&self, name: &str) -> String {
        self.dir.join(name).to_string_lossy().into_owned()
    }

    pub fn write(&self, name: &str, body: impl AsRef<[u8]>) -> Result<String, String> {
        let path = self.path(name);
        fs::write(&path, body).map_err(|e| format!("write {path}: {e}"))?;
        Ok(path)
    }

    pub fn mkdir(&self, name: &str) -> Result<String, String> {
        let path = self.path(name);
        fs::create_dir_all(&path).map_err(|e| format!("mkdir {path}: {e}"))?;
        Ok(path)
    }

    pub fn snapshot(&self) -> Result<Snapshot, String> {
        let mut out = Snapshot::new();
        let entries = fs::read_dir(&self.dir).map_err(|e| format!("read_dir: {e}"))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("read_dir entry: {e}"))?;
            let meta = entry.metadata().map_err(|e| format!("metadata: {e}"))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            out.push((name, meta.len(), meta.modified().ok()));
        }
        out.sort();
        Ok(out)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

pub fn load(path: &str) -> Result<Site, Error> {
    FileSiteConfig.load(path)
}

/// Writes `body` as `site.toml` in a fresh fixture and loads it.
pub fn load_str(body: &str) -> Result<Site, Error> {
    let fx = Fixture::new("str").map_err(|e| Error::new(ErrorCode::Internal, e))?;
    let path = fx
        .write("site.toml", body)
        .map_err(|e| Error::new(ErrorCode::Internal, e))?;
    load(&path)
}

pub fn expect_ok(r: Result<Site, Error>) -> Result<Site, String> {
    r.map_err(|err| format!("expected Ok, got {err:?}"))
}

pub fn expect_err(r: Result<Site, Error>) -> Result<Error, String> {
    match r {
        Err(err) => Ok(err),
        Ok(site) => Err(format!("expected Err, got {site:?}")),
    }
}

/// `err` is VALIDATION, has a `FieldErr { path, rule }` and its detail names `path`.
pub fn check_field(err: &Error, path: &str, rule: &str) -> TestResult {
    if err.code != ErrorCode::Validation {
        return Err(format!("{path}: code {:?}, want Validation", err.code));
    }
    if !err.fields.iter().any(|f| f.path == path && f.rule == rule) {
        return Err(format!(
            "{path}: no FieldErr({path}, {rule}) in {:?}",
            err.fields
        ));
    }
    if !err.detail.contains(path) {
        return Err(format!(
            "{path}: detail {:?} does not name the key",
            err.detail
        ));
    }
    Ok(())
}

/// `sentinel` appears in none of the error's detail, fields, Debug or Display text.
pub fn check_no_leak(err: &Error, sentinel: &str) -> TestResult {
    let mut texts = vec![err.detail.to_string(), format!("{err:?}"), format!("{err}")];
    for f in &err.fields {
        texts.push(f.path.to_string());
        texts.push(f.rule.to_string());
    }
    match texts.iter().find(|t| t.contains(sentinel)) {
        Some(t) => Err(format!("sentinel leaked into error text: {t}")),
        None => Ok(()),
    }
}

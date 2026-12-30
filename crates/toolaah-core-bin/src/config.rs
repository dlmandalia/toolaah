#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `--config` loading of `site.toml` (04-lld/02-w2-core-bin §1 step 1, §3; U2.03).
//!
//! [`load`] reads the file once and returns a [`SiteConfig`] shaped exactly like
//! `contracts/schemas/site.schema.json`:
//! - unknown keys are rejected at every level (`additionalProperties: false`), so `env`,
//!   `environment`, `env_file` and inline secrets such as `db.password` fail as `unknown_key`;
//! - every schema rule is checked: required keys, enums, value types, integer minimums (port
//!   1..=65535), non-empty strings, a non-empty `db.sync_standbys`, and no credentials in
//!   `db.url` or `ai_adapter.url` (the schema's pattern `://[^/@]*:[^/@]*@`);
//! - `[wa]` (the WhatsApp bridge's table, CR-209) is checked with the same rules: only
//!   `core_url`, `token_file`, `gowa_url`, `queue_dir` and `outbound_enabled`; the four strings
//!   required and non-empty, no credentials in the two URLs, and `outbound_enabled` a boolean.
//!   Core does not store or act on it, so [`SiteConfig`] has no field for it;
//! - absent keys take the schema defaults: `db.pool` 8/6/2, `db.lock_timeout_ms` 1000,
//!   `db.sync_standbys` `["vps"]`, `limits` 64 / 524288 / 10485760 / 65536, each per field.
//!   `db.sync_mode` has no default; it is one of `async`, `vps`, `any1`, `any2` and `single_node`
//!   (the PC-only mode with no standby, CR-205). `any1` / `any2` parse here and are refused at
//!   start-up (`app::load_config`).
//!
//! No environment variable is read (ADR-014, NFR-23); secrets are file paths only, opened by
//! [`crate::secrets::load`]. Every failure is a [`StartupError`] naming the dotted key and the
//! rule, never a value from the file; config errors exit 2, secret errors exit 3. U2.01 calls
//! [`load`] and [`crate::secrets::load`] at start-up and turns [`StartupError::exit_code`] into
//! the process exit.

use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use toml::{Table, Value};

/// `site.toml`, validated, with defaults filled in.
#[derive(Debug, Clone, PartialEq)]
pub struct SiteConfig {
    pub role: Role,
    pub site: String,
    pub http: Option<Http>,
    pub db: Db,
    pub ai_adapter: Option<AiAdapter>,
    pub tailnet: Option<Tailnet>,
    pub limits: Limits,
    pub paths: Option<Paths>,
}

/// `role`: this node's role (03-hld-deploy §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Primary,
    Standby,
    Wa,
}

/// `[http]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Http {
    pub port: Option<u16>,
}

/// `[db]`: the URL carries no password; passwords come from the two files.
#[derive(Debug, Clone, PartialEq)]
pub struct Db {
    pub url: String,
    pub password_file: PathBuf,
    pub mon_password_file: PathBuf,
    pub pool: Pool,
    pub lock_timeout_ms: u64,
    pub sync_standbys: Vec<String>,
    pub sync_mode: SyncMode,
}

/// `[db.pool]`: writes / reads / outbox+sweep.
#[derive(Debug, Clone, PartialEq)]
pub struct Pool {
    pub writes: u32,
    pub reads: u32,
    pub outbox: u32,
}

/// `db.sync_mode` (M1, A26): required, no default. `SingleNode` is the explicit PC-only opt-in
/// with no standby (CR-205).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncMode {
    Async,
    Vps,
    Any1,
    Any2,
    SingleNode,
}

/// `[ai_adapter]`.
#[derive(Debug, Clone, PartialEq)]
pub struct AiAdapter {
    pub url: String,
}

/// `[tailnet]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Tailnet {
    pub host: Option<String>,
}

/// `[limits]`.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    pub concurrency: u32,
    pub body_bytes: u64,
    pub file_bytes: u64,
    pub chunk_bytes: u64,
}

/// `[paths]`: no children are defined yet, so only an empty table is valid.
#[derive(Debug, Clone, PartialEq)]
pub struct Paths {}

/// A start-up failure. Its text holds key names, rule names, file paths and line/column numbers
/// only, never a value read from `site.toml` or a secret file. U2.01 adds the exit 4 and 5 cases.
#[derive(Debug)]
#[non_exhaustive]
pub enum StartupError {
    /// `site.toml` is unreadable, not TOML, or breaks the schema. `key` is `config` for
    /// file-level faults; `at` is the line and column of a syntax error.
    Config {
        path: PathBuf,
        key: String,
        rule: &'static str,
        at: Option<(usize, usize)>,
    },
    /// A secret file named by `key` is missing, unreadable, not UTF-8 or empty.
    Secret {
        key: &'static str,
        path: PathBuf,
        rule: &'static str,
    },
}

impl StartupError {
    /// The process exit code: 2 for config, 3 for secrets.
    pub fn exit_code(&self) -> u8 {
        match self {
            StartupError::Config { .. } => 2,
            StartupError::Secret { .. } => 3,
        }
    }

    /// The dotted key at fault, e.g. `db.sync_mode` or `db.sync_standbys[0]`.
    pub fn key(&self) -> &str {
        match self {
            StartupError::Config { key, .. } => key,
            StartupError::Secret { key, .. } => key,
        }
    }
}

impl fmt::Display for StartupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StartupError::Config {
                path,
                key,
                rule,
                at,
            } => {
                write!(f, "site.toml {}: {key}: {rule}", path.display())?;
                if let Some((line, column)) = at {
                    write!(f, " at line {line}, column {column}")?;
                }
                Ok(())
            }
            StartupError::Secret { key, path, rule } => {
                write!(f, "secret file {key} {}: {rule}", path.display())
            }
        }
    }
}

impl std::error::Error for StartupError {}

/// Reads and validates `site.toml` at `path`.
pub fn load(path: &Path) -> Result<SiteConfig, StartupError> {
    let err = |key: String, rule, at| StartupError::Config {
        path: path.to_path_buf(),
        key,
        rule,
        at,
    };
    let bytes = fs::read(path).map_err(|e| {
        let rule = if e.kind() == ErrorKind::NotFound {
            "missing"
        } else {
            "io"
        };
        err(FILE.into(), rule, None)
    })?;
    let text = String::from_utf8(bytes).map_err(|_| err(FILE.into(), "syntax", None))?;
    // The parser's message quotes the source, so only its position is kept.
    let table: Table = toml::from_str(&text).map_err(|e| {
        let at = e.span().map(|span| line_column(&text, span.start));
        err(FILE.into(), "syntax", at)
    })?;
    site_config(&table).map_err(|f| err(f.key, f.rule, None))
}

/// The key named by file-level errors.
const FILE: &str = "config";

/// A schema violation before the file path is attached.
struct Fault {
    key: String,
    rule: &'static str,
}

type Res<T> = Result<T, Fault>;

fn fault(key: String, rule: &'static str) -> Fault {
    Fault { key, rule }
}

fn line_column(text: &str, offset: usize) -> (usize, usize) {
    let before = text.get(..offset).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, column)
}

fn site_config(t: &Table) -> Res<SiteConfig> {
    only(
        t,
        "",
        &[
            "role",
            "site",
            "http",
            "db",
            "ai_adapter",
            "tailnet",
            "limits",
            "paths",
            "wa",
        ],
    )?;
    let role = required(
        choice(
            t,
            "",
            "role",
            &[
                ("primary", Role::Primary),
                ("standby", Role::Standby),
                ("wa", Role::Wa),
            ],
        )?,
        "",
        "role",
    )?;
    let site = required(string(t, "", "site")?, "", "site")?.to_string();
    let http = match table(t, "", "http")? {
        Some(h) => {
            only(h, "http", &["port"])?;
            Some(Http {
                port: uint(h, "http", "port")?,
            })
        }
        None => None,
    };
    let db = db(required(table(t, "", "db")?, "", "db")?)?;
    let ai_adapter = match table(t, "", "ai_adapter")? {
        Some(a) => {
            only(a, "ai_adapter", &["url"])?;
            Some(AiAdapter {
                url: url(
                    required(string(a, "ai_adapter", "url")?, "ai_adapter", "url")?,
                    "ai_adapter",
                )?,
            })
        }
        None => None,
    };
    let tailnet = match table(t, "", "tailnet")? {
        Some(n) => {
            only(n, "tailnet", &["host"])?;
            Some(Tailnet {
                host: string(n, "tailnet", "host")?.map(str::to_string),
            })
        }
        None => None,
    };
    let limits = match table(t, "", "limits")? {
        Some(l) => {
            const P: &str = "limits";
            only(
                l,
                P,
                &["concurrency", "body_bytes", "file_bytes", "chunk_bytes"],
            )?;
            Limits {
                concurrency: uint(l, P, "concurrency")?.unwrap_or(64),
                body_bytes: uint(l, P, "body_bytes")?.unwrap_or(524_288),
                file_bytes: uint(l, P, "file_bytes")?.unwrap_or(10_485_760),
                chunk_bytes: uint(l, P, "chunk_bytes")?.unwrap_or(65_536),
            }
        }
        None => Limits {
            concurrency: 64,
            body_bytes: 524_288,
            file_bytes: 10_485_760,
            chunk_bytes: 65_536,
        },
    };
    let paths = match table(t, "", "paths")? {
        Some(p) => {
            only(p, "paths", &[])?;
            Some(Paths {})
        }
        None => None,
    };
    if let Some(w) = table(t, "", "wa")? {
        wa(w)?;
    }
    Ok(SiteConfig {
        role,
        site,
        http,
        db,
        ai_adapter,
        tailnet,
        limits,
        paths,
    })
}

fn db(t: &Table) -> Res<Db> {
    const P: &str = "db";
    only(
        t,
        P,
        &[
            "url",
            "password_file",
            "mon_password_file",
            "pool",
            "lock_timeout_ms",
            "sync_standbys",
            "sync_mode",
        ],
    )?;
    let url = url(required(string(t, P, "url")?, P, "url")?, P)?;
    let password_file = required(string(t, P, "password_file")?, P, "password_file")?.into();
    let mon_password_file =
        required(string(t, P, "mon_password_file")?, P, "mon_password_file")?.into();
    let pool = match table(t, P, "pool")? {
        Some(p) => {
            const Q: &str = "db.pool";
            only(p, Q, &["writes", "reads", "outbox"])?;
            Pool {
                writes: uint(p, Q, "writes")?.unwrap_or(8),
                reads: uint(p, Q, "reads")?.unwrap_or(6),
                outbox: uint(p, Q, "outbox")?.unwrap_or(2),
            }
        }
        None => Pool {
            writes: 8,
            reads: 6,
            outbox: 2,
        },
    };
    let lock_timeout_ms = uint(t, P, "lock_timeout_ms")?.unwrap_or(1000);
    let sync_standbys = match t.get("sync_standbys") {
        None => vec!["vps".to_string()],
        Some(Value::Array(items)) => {
            if items.is_empty() {
                return Err(fault(key(P, "sync_standbys"), "min_items"));
            }
            let mut names = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                let at = format!("db.sync_standbys[{i}]");
                match item {
                    Value::String(s) if s.is_empty() => return Err(fault(at, "min_length")),
                    Value::String(s) => names.push(s.clone()),
                    _ => return Err(fault(at, "type")),
                }
            }
            names
        }
        Some(_) => return Err(fault(key(P, "sync_standbys"), "type")),
    };
    let sync_mode = required(
        choice(
            t,
            P,
            "sync_mode",
            &[
                ("async", SyncMode::Async),
                ("vps", SyncMode::Vps),
                ("any1", SyncMode::Any1),
                ("any2", SyncMode::Any2),
                ("single_node", SyncMode::SingleNode),
            ],
        )?,
        P,
        "sync_mode",
    )?;
    Ok(Db {
        url,
        password_file,
        mon_password_file,
        pool,
        lock_timeout_ms,
        sync_standbys,
        sync_mode,
    })
}

/// `[wa]`: validated only; core ignores the bridge's values.
fn wa(t: &Table) -> Res<()> {
    const P: &str = "wa";
    only(
        t,
        P,
        &[
            "core_url",
            "token_file",
            "gowa_url",
            "queue_dir",
            "outbound_enabled",
        ],
    )?;
    for name in ["core_url", "token_file", "gowa_url", "queue_dir"] {
        let value = required(string(t, P, name)?, P, name)?;
        if name.ends_with("_url") && has_credentials(value) {
            return Err(fault(key(P, name), "no_credentials"));
        }
    }
    match t.get("outbound_enabled") {
        None | Some(Value::Boolean(_)) => Ok(()),
        Some(_) => Err(fault(key(P, "outbound_enabled"), "type")),
    }
}

fn key(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{prefix}.{name}")
    }
}

/// Fails on the first key of `t` not in `allowed`.
fn only(t: &Table, prefix: &str, allowed: &[&str]) -> Res<()> {
    match t.keys().find(|k| !allowed.contains(&k.as_str())) {
        Some(k) => Err(fault(key(prefix, k), "unknown_key")),
        None => Ok(()),
    }
}

fn required<T>(value: Option<T>, prefix: &str, name: &str) -> Res<T> {
    value.ok_or_else(|| fault(key(prefix, name), "required"))
}

fn table<'a>(t: &'a Table, prefix: &str, name: &str) -> Res<Option<&'a Table>> {
    match t.get(name) {
        None => Ok(None),
        Some(Value::Table(inner)) => Ok(Some(inner)),
        Some(_) => Err(fault(key(prefix, name), "type")),
    }
}

/// A string with `minLength: 1`.
fn string<'a>(t: &'a Table, prefix: &str, name: &str) -> Res<Option<&'a str>> {
    match t.get(name) {
        None => Ok(None),
        Some(Value::String(s)) if s.is_empty() => Err(fault(key(prefix, name), "min_length")),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(fault(key(prefix, name), "type")),
    }
}

/// An integer `>= 1` that fits `T`; `u16` also gives the port's 65535 maximum.
fn uint<T: TryFrom<i64>>(t: &Table, prefix: &str, name: &str) -> Res<Option<T>> {
    match t.get(name) {
        None => Ok(None),
        Some(Value::Integer(i)) if *i >= 1 => T::try_from(*i)
            .map(Some)
            .map_err(|_| fault(key(prefix, name), "range")),
        Some(Value::Integer(_)) => Err(fault(key(prefix, name), "range")),
        Some(_) => Err(fault(key(prefix, name), "type")),
    }
}

fn choice<T: Copy>(t: &Table, prefix: &str, name: &str, options: &[(&str, T)]) -> Res<Option<T>> {
    match t.get(name) {
        None => Ok(None),
        Some(Value::String(s)) => options
            .iter()
            .find(|(text, _)| text == s)
            .map(|(_, value)| Some(*value))
            .ok_or_else(|| fault(key(prefix, name), "enum")),
        Some(_) => Err(fault(key(prefix, name), "type")),
    }
}

/// `<prefix>.url`, already a non-empty string: no credentials in it.
fn url(value: &str, prefix: &str) -> Res<String> {
    if has_credentials(value) {
        Err(fault(key(prefix, "url"), "no_credentials"))
    } else {
        Ok(value.to_string())
    }
}

/// The schema's `not: { pattern: "://[^/@]*:[^/@]*@" }`, unanchored: after some `://`, the run
/// up to the first `/` or `@` holds a `:` and ends at `@`.
fn has_credentials(url: &str) -> bool {
    url.match_indices("://").any(|(i, sep)| {
        let rest = url.get(i + sep.len()..).unwrap_or("");
        match rest.find(['/', '@']) {
            Some(end) => {
                rest.get(end..).is_some_and(|r| r.starts_with('@'))
                    && rest.get(..end).is_some_and(|run| run.contains(':'))
            }
            None => false,
        }
    })
}

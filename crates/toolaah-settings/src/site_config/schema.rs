//! The rules of `contracts/schemas/site.schema.json` over a parsed `site.toml`. Field errors carry
//! key paths and rule names only, never values.

use toml::{Table, Value};
use toolaah_ports::{Error, ErrorCode, FieldErr, Role, Site};

const TOP: &[&str] = &[
    "role",
    "site",
    "http",
    "db",
    "ai_adapter",
    "tailnet",
    "limits",
    "paths",
    "wa",
];
const DB: &[&str] = &[
    "url",
    "password_file",
    "mon_password_file",
    "pool",
    "lock_timeout_ms",
    "sync_standbys",
    "sync_mode",
];
const POOL: &[&str] = &["writes", "reads", "outbox"];
const WA: &[&str] = &[
    "core_url",
    "token_file",
    "gowa_url",
    "queue_dir",
    "outbound_enabled",
];
const LIMITS: &[&str] = &["concurrency", "body_bytes", "file_bytes", "chunk_bytes"];
const ROLES: &[(&str, Role)] = &[
    ("primary", Role::Primary),
    ("standby", Role::Standby),
    ("wa", Role::Wa),
];
const SYNC_MODES: &[(&str, ())] = &[
    ("async", ()),
    ("vps", ()),
    ("any1", ()),
    ("any2", ()),
    ("single_node", ()),
];

/// Checks `doc` against the schema and returns the `Site`, or one error listing every broken key.
pub(super) fn validate(doc: &Table) -> Result<Site, Error> {
    let mut c = Check::default();
    c.known(doc, "", TOP);
    let role = c.one_of(doc, "", "role", ROLES);
    let site = c.string(doc, "", "site", true);
    if let Some(http) = c.table(doc, "", "http", false) {
        c.known(http, "http", &["port"]);
        c.int(http, "http", "port", 65535);
    }
    if let Some(db) = c.table(doc, "", "db", true) {
        c.known(db, "db", DB);
        c.url(db, "db", "url", true);
        c.string(db, "db", "password_file", true);
        c.string(db, "db", "mon_password_file", true);
        c.one_of(db, "db", "sync_mode", SYNC_MODES);
        c.int(db, "db", "lock_timeout_ms", i64::MAX);
        c.standbys(db, "db");
        if let Some(pool) = c.table(db, "db", "pool", false) {
            c.known(pool, "db.pool", POOL);
            for key in POOL {
                c.int(pool, "db.pool", key, i64::MAX);
            }
        }
    }
    if let Some(ai) = c.table(doc, "", "ai_adapter", false) {
        c.known(ai, "ai_adapter", &["url"]);
        c.url(ai, "ai_adapter", "url", true);
    }
    if let Some(tailnet) = c.table(doc, "", "tailnet", false) {
        c.known(tailnet, "tailnet", &["host"]);
        c.string(tailnet, "tailnet", "host", false);
    }
    if let Some(limits) = c.table(doc, "", "limits", false) {
        c.known(limits, "limits", LIMITS);
        for key in LIMITS {
            c.int(limits, "limits", key, i64::MAX);
        }
    }
    if let Some(paths) = c.table(doc, "", "paths", false) {
        c.known(paths, "paths", &[]);
    }
    if let Some(wa) = c.table(doc, "", "wa", false) {
        c.known(wa, "wa", WA);
        c.url(wa, "wa", "core_url", true);
        c.string(wa, "wa", "token_file", true);
        c.url(wa, "wa", "gowa_url", true);
        c.string(wa, "wa", "queue_dir", true);
        c.boolean(wa, "wa", "outbound_enabled");
    }
    match (role, site) {
        (Some(role), Some(site)) if c.errs.is_empty() => Ok(Site::new(role, site)),
        _ => Err(c.into_error()),
    }
}

/// Collects one `FieldErr` per broken key.
#[derive(Default)]
struct Check {
    errs: Vec<FieldErr>,
}

impl Check {
    fn fail(&mut self, path: String, rule: &'static str) {
        self.errs.push(FieldErr::new(path, rule));
    }

    fn into_error(self) -> Error {
        let list: Vec<String> = self
            .errs
            .iter()
            .map(|f| format!("{} ({})", f.path, f.rule))
            .collect();
        let mut err = Error::new(
            ErrorCode::Validation,
            format!("site.toml: {}", list.join(", ")),
        );
        err.fields.extend(self.errs);
        err
    }

    /// Flags every key of `t` that is not in `allowed`.
    fn known(&mut self, t: &Table, at: &str, allowed: &[&str]) {
        for key in t.keys() {
            if !allowed.contains(&key.as_str()) {
                self.fail(join(at, key), "unknown_key");
            }
        }
    }

    fn table<'a>(
        &mut self,
        t: &'a Table,
        at: &str,
        key: &str,
        required: bool,
    ) -> Option<&'a Table> {
        match t.get(key) {
            None => {
                if required {
                    self.fail(join(at, key), "required");
                }
                None
            }
            Some(Value::Table(v)) => Some(v),
            Some(_) => {
                self.fail(join(at, key), "type");
                None
            }
        }
    }

    /// A string with `minLength: 1`.
    fn string<'a>(&mut self, t: &'a Table, at: &str, key: &str, required: bool) -> Option<&'a str> {
        match t.get(key) {
            None => {
                if required {
                    self.fail(join(at, key), "required");
                }
                None
            }
            Some(Value::String(s)) if s.is_empty() => {
                self.fail(join(at, key), "min_length");
                None
            }
            Some(Value::String(s)) => Some(s),
            Some(_) => {
                self.fail(join(at, key), "type");
                None
            }
        }
    }

    /// A non-empty string that must not match `://[^/@]*:[^/@]*@`.
    fn url(&mut self, t: &Table, at: &str, key: &str, required: bool) {
        if self
            .string(t, at, key, required)
            .is_some_and(has_credentials)
        {
            self.fail(join(at, key), "no_credentials");
        }
    }

    /// A required enum value.
    fn one_of<T: Copy>(
        &mut self,
        t: &Table,
        at: &str,
        key: &str,
        allowed: &[(&str, T)],
    ) -> Option<T> {
        let found = match t.get(key) {
            None => {
                self.fail(join(at, key), "required");
                return None;
            }
            Some(Value::String(s)) => allowed.iter().find(|(name, _)| name == s).map(|(_, v)| *v),
            Some(_) => None,
        };
        if found.is_none() {
            self.fail(join(at, key), "enum");
        }
        found
    }

    /// An optional integer in `1..=max`.
    fn int(&mut self, t: &Table, at: &str, key: &str, max: i64) {
        match t.get(key) {
            None => {}
            Some(Value::Integer(n)) if (1..=max).contains(n) => {}
            Some(Value::Integer(_)) => self.fail(join(at, key), "range"),
            Some(_) => self.fail(join(at, key), "type"),
        }
    }

    /// An optional boolean.
    fn boolean(&mut self, t: &Table, at: &str, key: &str) {
        match t.get(key) {
            None | Some(Value::Boolean(_)) => {}
            Some(_) => self.fail(join(at, key), "type"),
        }
    }

    /// `sync_standbys`: an optional array of at least one non-empty string.
    fn standbys(&mut self, t: &Table, at: &str) {
        let path = join(at, "sync_standbys");
        match t.get("sync_standbys") {
            None => {}
            Some(Value::Array(items)) if items.is_empty() => self.fail(path, "min_items"),
            Some(Value::Array(items)) => {
                for (i, item) in items.iter().enumerate() {
                    match item {
                        Value::String(s) if !s.is_empty() => {}
                        Value::String(_) => self.fail(format!("{path}[{i}]"), "min_length"),
                        _ => self.fail(format!("{path}[{i}]"), "type"),
                    }
                }
            }
            Some(_) => self.fail(path, "type"),
        }
    }
}

fn join(at: &str, key: &str) -> String {
    if at.is_empty() {
        key.to_owned()
    } else {
        format!("{at}.{key}")
    }
}

/// The schema's `://[^/@]*:[^/@]*@`: after some `://`, the text up to the first `/` or `@` holds a
/// `:` and ends at `@`.
fn has_credentials(url: &str) -> bool {
    url.match_indices("://").any(|(i, _)| {
        let rest = url.get(i + 3..).unwrap_or_default();
        rest.find(['/', '@']).is_some_and(|end| {
            rest.as_bytes().get(end) == Some(&b'@')
                && rest.get(..end).is_some_and(|a| a.contains(':'))
        })
    })
}

//! `site.toml` for `sheet_import` (ADR-014): validated by `FileSiteConfig`, password from
//! `db.password_file` only, no environment variable.

use std::fmt;
use std::fs;
use std::path::Path;

use toolaah_ports::SiteConfig;
use toolaah_settings::site_config::FileSiteConfig;

use super::args::Mode;

/// What `sheet_import` takes from `site.toml`. `Debug` prints the URL as `***`.
#[derive(Clone)]
pub struct ImportConfig {
    /// `site`.
    pub site: String,
    /// `db.url` with `<user>:<password>` as its userinfo.
    url: String,
    /// Standbys `db.sync_mode` needs: 0 for `async` and `single_node`, 1 for `vps`.
    pub standbys_needed: u8,
}

impl ImportConfig {
    /// The connection URL, password included. Never print it.
    pub fn db_url(&self) -> &str {
        &self.url
    }
}

impl fmt::Debug for ImportConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImportConfig")
            .field("site", &self.site)
            .field("url", &"***")
            .field("standbys_needed", &self.standbys_needed)
            .finish()
    }
}

/// Loads `path`: `FileSiteConfig` first (every schema rule, unknown keys, no password in the URL),
/// then `db.url`, `db.password_file` and `db.sync_mode`. Errors name keys and paths, never a
/// value from a file.
pub fn load_config(path: &Path) -> Result<ImportConfig, String> {
    let shown = path.display();
    let text = path
        .to_str()
        .ok_or_else(|| format!("config {shown}: the path is not UTF-8"))?;
    let site = FileSiteConfig.load(text).map_err(|e| {
        let mut msg = format!("config {shown}: {}", e.detail);
        for field in &e.fields {
            msg.push_str(&format!("; {}: {}", field.path, field.rule));
        }
        msg
    })?;
    let doc = fs::read_to_string(path)
        .ok()
        .and_then(|t| t.parse::<toml::Table>().ok())
        .ok_or_else(|| format!("config {shown}: cannot read the file"))?;
    let db = doc.get("db").and_then(toml::Value::as_table);
    let key = |name: &str| {
        db.and_then(|t| t.get(name))
            .and_then(toml::Value::as_str)
            .ok_or_else(|| format!("config {shown}: db.{name} is required"))
    };
    let standbys_needed = match key("sync_mode")? {
        "async" | "single_node" => 0,
        "vps" => 1,
        _ => return Err(format!("config {shown}: db.sync_mode: reserved")),
    };
    let password = read_password(key("password_file")?)?;
    let url = with_password(key("url")?, &password)
        .ok_or_else(|| format!("config {shown}: db.url: format"))?;
    Ok(ImportConfig {
        site: site.site,
        url,
        standbys_needed,
    })
}

/// The trimmed, non-empty content of the password file.
fn read_password(file: &str) -> Result<String, String> {
    let bytes = fs::read(file).map_err(|e| {
        format!(
            "db.password_file {file}: cannot read ({})",
            if e.kind() == std::io::ErrorKind::NotFound {
                "missing"
            } else {
                "io"
            }
        )
    })?;
    let text = String::from_utf8(bytes)
        .map_err(|_| format!("db.password_file {file}: not valid UTF-8"))?;
    match text.trim() {
        "" => Err(format!("db.password_file {file}: empty")),
        pw => Ok(pw.to_owned()),
    }
}

/// `url` with `<user>:<password>` as its userinfo: the user `url` names, or `toolaah_app` when it
/// names none, as core-bin builds its pool URL. `None` without a `://`.
fn with_password(url: &str, password: &str) -> Option<String> {
    let sep = url.find("://")?;
    let (scheme, rest) = url.split_at(sep.checked_add(3)?);
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let auth = rest.get(..auth_end)?;
    let (user, host) = match auth.rfind('@') {
        Some(at) => (auth.get(..at)?, rest.get(at.checked_add(1)?..)?),
        None => ("toolaah_app", rest),
    };
    let user = user.split(':').next().unwrap_or(user);
    let user = if user.is_empty() { "toolaah_app" } else { user };
    Some(format!("{scheme}{user}:{}@{host}", pct_encode(password)))
}

/// Percent-encodes everything but the URL unreserved characters.
fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The production guard: `--apply` on any `site` other than exactly `test` needs `--confirm-prod`.
pub fn guard(site: &str, mode: Mode, confirm_prod: bool) -> Result<(), String> {
    if mode == Mode::Apply && site != "test" && !confirm_prod {
        return Err(format!(
            "--apply on site `{site}` is a production import: it also needs --confirm-prod; \
             nothing was written"
        ));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    const SENTINEL: &str = "S3ntinel-pw:@/%7Cx";

    /// A temp dir with `site.toml` (the given `site`, `sync_mode` and URL) and a password file.
    fn write_site(name: &str, site: &str, sync_mode: &str, url: &str, pw: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cr208-cfg-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let pw_file = dir.join("pw");
        fs::write(&pw_file, pw).unwrap();
        let toml = format!(
            "role = \"primary\"\nsite = \"{site}\"\n\n[db]\nurl = \"{url}\"\n\
             password_file = {:?}\nmon_password_file = \"/nonexistent/mon\"\n\
             sync_mode = \"{sync_mode}\"\n",
            pw_file.display().to_string()
        );
        let path = dir.join("site.toml");
        fs::write(&path, toml).unwrap();
        path
    }

    #[test]
    fn loads_url_user_and_sync_mode() {
        let p = write_site(
            "ok",
            "pc",
            "single_node",
            "postgres://127.0.0.1:5432/toolaah",
            &format!("  {SENTINEL}\n"),
        );
        let cfg = load_config(&p).unwrap();
        assert_eq!(cfg.site, "pc");
        assert_eq!(cfg.standbys_needed, 0);
        assert_eq!(
            cfg.db_url(),
            "postgres://toolaah_app:S3ntinel-pw%3A%40%2F%257Cx@127.0.0.1:5432/toolaah"
        );
        let p = write_site(
            "user",
            "test",
            "vps",
            "postgres://importer@db:5432/t",
            SENTINEL,
        );
        let cfg = load_config(&p).unwrap();
        assert_eq!(cfg.standbys_needed, 1);
        assert!(cfg.db_url().starts_with("postgres://importer:"));
    }

    #[test]
    fn password_never_in_debug_or_errors() {
        let p = write_site("dbg", "pc", "async", "postgres://h/d", SENTINEL);
        let cfg = load_config(&p).unwrap();
        let debug = format!("{cfg:?}");
        assert!(
            !debug.contains(SENTINEL) && !debug.contains("S3ntinel"),
            "{debug}"
        );
        assert!(debug.contains("***"));

        let mut errors = Vec::new();
        for (name, sync, url) in [
            ("rsv", "any1", "postgres://h/d"),
            ("fmt", "async", "no-scheme"),
            ("inl", "async", "postgres://u:S3ntinel@h/d"),
        ] {
            errors.push(load_config(&write_site(name, "pc", sync, url, SENTINEL)).unwrap_err());
        }
        errors.push(guard("pc", Mode::Apply, false).unwrap_err());
        for e in &errors {
            assert!(!e.contains("S3ntinel"), "{e}");
        }
    }

    #[test]
    fn bad_configs_are_errors() {
        let blank = write_site("blank", "test", "async", "postgres://h/d", " \n\t");
        assert!(load_config(&blank).unwrap_err().contains("empty"));
        let missing = write_site("miss", "test", "async", "postgres://h/d", "x");
        fs::remove_file(missing.with_file_name("pw")).unwrap();
        assert!(load_config(&missing).unwrap_err().contains("missing"));
        let reserved = write_site("any2", "test", "any2", "postgres://h/d", "x");
        assert!(load_config(&reserved).unwrap_err().contains("reserved"));
        let unknown = write_site("unk", "test", "async", "postgres://h/d", "x");
        let text = fs::read_to_string(&unknown).unwrap();
        fs::write(&unknown, format!("env = \"prod\"\n{text}")).unwrap();
        assert!(load_config(&unknown).is_err());
        assert!(load_config(Path::new("/nonexistent/site.toml")).is_err());
    }

    #[test]
    fn production_guard() {
        assert!(guard("test", Mode::Apply, false).is_ok());
        assert!(guard("pc", Mode::DryRun, false).is_ok());
        assert!(guard("pc", Mode::Apply, true).is_ok());
        for site in ["pc", "vps", "TEST", "test-prod", "prod", " test"] {
            assert!(guard(site, Mode::Apply, false).is_err(), "{site}");
        }
    }
}

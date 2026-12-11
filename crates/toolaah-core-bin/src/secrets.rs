#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Secret files named by `site.toml` (04-lld/02-w2-core-bin §1 step 2, §3; ADR-014; U2.03).
//!
//! [`load`] reads `db.password_file` and `db.mon_password_file` once, trims leading and
//! trailing whitespace (`str::trim`) and requires a non-empty UTF-8 value. A missing,
//! unreadable, non-UTF-8 or empty file is a [`StartupError::Secret`] naming the key and the
//! path, never the contents, and exits 3. A [`Secret`] prints `***` in `Debug` and `Display`;
//! its value is reachable only through [`Secret::expose`].

use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

use crate::config::{SiteConfig, StartupError};

/// The two Postgres role passwords.
#[derive(Debug)]
pub struct Secrets {
    pub password: Secret,
    pub mon_password: Secret,
}

/// A trimmed secret value; prints `***`.
pub struct Secret(String);

impl Secret {
    /// The secret value.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// Reads the secret files that `cfg.db` names.
pub fn load(cfg: &SiteConfig) -> Result<Secrets, StartupError> {
    Ok(Secrets {
        password: read("db.password_file", &cfg.db.password_file)?,
        mon_password: read("db.mon_password_file", &cfg.db.mon_password_file)?,
    })
}

fn read(key: &'static str, path: &Path) -> Result<Secret, StartupError> {
    let err = |rule| StartupError::Secret {
        key,
        path: path.to_path_buf(),
        rule,
    };
    let bytes = fs::read(path).map_err(|e| {
        err(if e.kind() == ErrorKind::NotFound {
            "missing"
        } else {
            "io"
        })
    })?;
    let text = String::from_utf8(bytes).map_err(|_| err("io"))?;
    match text.trim() {
        "" => Err(err("empty")),
        value => Ok(Secret(value.to_string())),
    }
}

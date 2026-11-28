//! U1.5 M04 `SiteConfig::load` (03-hld-modules §2 M04; 04-lld/02-w2-core-bin §3; ADR-014).
//!
//! `FileSiteConfig` implements the `toolaah_ports::SiteConfig` port. `load(path)` reads one
//! `site.toml`, parses it with the `toml` crate, checks every rule of
//! `contracts/schemas/site.schema.json` and returns `Site { role, site }`.
//!
//! - No environment: nothing here reads env vars. Keys such as `env`, `environment` or `env_file`
//!   are unknown keys, so they fail (NFR-23).
//! - Secrets as paths: `db.password_file` and `db.mon_password_file` are checked as non-empty
//!   strings and never opened. Inline secrets are unknown keys, and URLs with credentials fail
//!   (NFR-13, NFR-6).
//! - Unknown keys are rejected at every level.
//! - Zero writes: `load` reads the one file and touches nothing else.
//! - Every failure is `ErrorCode::Validation` with a `FieldErr { path, rule }` per broken key. Error
//!   text holds key paths, rule names and line/column only, never a value from the file.
//!
//! Hand-off to U2.03 (`toolaah-core-bin` `config.rs`, `secrets.rs`): it reads and trims the secret
//! files, applies schema defaults, prints secrets as `***` and maps start-up errors to exit codes.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

mod schema;

use std::fs;
use std::ops::Range;

use toolaah_ports::{Error, ErrorCode, Site, SiteConfig};

/// The M04 `SiteConfig` port over a `site.toml` file on disk.
#[derive(Clone, Copy, Debug, Default)]
pub struct FileSiteConfig;

impl SiteConfig for FileSiteConfig {
    fn load(&self, path: &str) -> Result<Site, Error> {
        let bytes = fs::read(path)
            .map_err(|e| invalid(format!("site.toml: cannot read file ({:?})", e.kind())))?;
        let text =
            String::from_utf8(bytes).map_err(|_| invalid("site.toml: not valid UTF-8".into()))?;
        // The toml error's Display quotes the source line, so only its position is kept.
        let doc = text
            .parse::<toml::Table>()
            .map_err(|e| invalid(syntax_detail(&text, e.span())))?;
        schema::validate(&doc)
    }
}

fn invalid(detail: String) -> Error {
    Error::new(ErrorCode::Validation, detail)
}

/// Line and column of a TOML syntax error, without any source text.
fn syntax_detail(text: &str, span: Option<Range<usize>>) -> String {
    match span.and_then(|s| text.get(..s.start)) {
        Some(before) => {
            let line = before.matches('\n').count() + 1;
            let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
            format!("site.toml: invalid TOML at line {line}, column {col}")
        }
        None => "site.toml: invalid TOML".into(),
    }
}

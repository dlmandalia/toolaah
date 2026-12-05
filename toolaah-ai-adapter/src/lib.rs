//! M29 toolaah-ai-adapter: `POST /v1/extract`, per-job provider chain,
//! permits and the `mock` provider (03-hld-modules §2).
//!
//! Modules are registered by the build script (`.config/registry.rs`): add
//! `src/<unit>/mod.rs` or `src/<name>.rs` and edit nothing here.
//!
//! The thin `main` (CR-053) reads the port with [`listen_port`], builds a
//! `ChainAdapter` over [`providers`] on the system clock, binds `0.0.0.0:<port>`
//! and calls [`serve`]. Config comes from `site.toml` only (ADR-014).
#![forbid(unsafe_code)]

// CR-002: link contract crates on W0 stubs until feature units use them.
use toolaah_types as _;
include!(concat!(env!("OUT_DIR"), "/mods.rs"));

pub use listener::{ConfigError, listen_port, providers, serve};

/// The listener's config, registry and serve steps (CR-053).
mod listener {
    #![deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]

    use std::collections::HashMap;
    use std::fmt;
    use std::future::Future;
    use std::io::ErrorKind;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use tokio::net::TcpListener;
    use toml::{Table, Value};
    use toolaah_ports::AiAdapter;

    use crate::chain::ChainProvider;
    use crate::http;

    /// A `site.toml` that gives no usable listen port. Its `Display` is one line
    /// naming the file and the key.
    #[derive(Debug)]
    pub struct ConfigError {
        /// The `site.toml` path.
        pub path: PathBuf,
        /// The key at fault, or `config` for the file itself.
        pub key: &'static str,
        /// What is wrong, on one line.
        pub reason: String,
    }

    impl fmt::Display for ConfigError {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "{}: {}: {}", self.path.display(), self.key, self.reason)
        }
    }

    impl std::error::Error for ConfigError {}

    /// The listen port from `site.toml` at `path`: the explicit port in
    /// `[ai_adapter].url` (the address core dials), else `[http].port`. Other
    /// keys are ignored. No default: a file with neither is an error.
    pub fn listen_port(path: &Path) -> Result<u16, ConfigError> {
        let err = |key, reason: String| ConfigError {
            path: path.to_path_buf(),
            key,
            reason: one_line(&reason),
        };
        let text = std::fs::read_to_string(path).map_err(|e| {
            let reason = match e.kind() {
                ErrorKind::NotFound => "missing".to_owned(),
                _ => format!("unreadable: {e}"),
            };
            err("config", reason)
        })?;
        let table: Table = toml::from_str(&text).map_err(|e| {
            let at = e
                .span()
                .map(|s| format!(" at byte {}", s.start))
                .unwrap_or_default();
            err("config", format!("not TOML{at}: {}", e.message()))
        })?;
        if let Some(url) = table.get("ai_adapter").and_then(|t| t.get("url")) {
            let Value::String(url) = url else {
                return Err(err("ai_adapter.url", "not a string".to_owned()));
            };
            if let Some(port) = url_port(url).map_err(|reason| err("ai_adapter.url", reason))? {
                return Ok(port);
            }
        }
        match table.get("http").and_then(|t| t.get("port")) {
            Some(Value::Integer(n)) => u16::try_from(*n)
                .ok()
                .filter(|p| *p != 0)
                .ok_or_else(|| err("http.port", format!("{n} is not in 1..65535"))),
            Some(_) => Err(err("http.port", "not an integer".to_owned())),
            None => Err(err(
                "http.port",
                "missing, and ai_adapter.url has no port".to_owned(),
            )),
        }
    }

    /// The explicit port in `scheme://host[:port][/path]`, if any.
    fn url_port(url: &str) -> Result<Option<u16>, String> {
        let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        let host_port = authority.rsplit_once('@').map_or(authority, |(_, hp)| hp);
        // A bracketed IPv6 host keeps its colons inside the brackets.
        let after_host = host_port
            .rsplit_once(']')
            .map_or(host_port, |(_, tail)| tail);
        let Some((_, port)) = after_host.rsplit_once(':') else {
            return Ok(None);
        };
        port.parse::<u16>()
            .ok()
            .filter(|p| *p != 0)
            .map(Some)
            .ok_or_else(|| format!("port {port:?} is not in 1..65535"))
    }

    /// Joins a multi-line message into one line.
    fn one_line(s: &str) -> String {
        s.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// Providers the listener's chain runs, keyed by `chain[].provider`. Empty
    /// until CR-054 registers the provider impls.
    pub fn providers() -> HashMap<String, Arc<dyn ChainProvider>> {
        HashMap::new()
    }

    /// Serves [`http::router`] over `adapter` on `listener` until `shutdown`
    /// completes and in-flight requests finish (axum graceful shutdown).
    pub async fn serve<F>(
        listener: TcpListener,
        adapter: Arc<dyn AiAdapter>,
        shutdown: F,
    ) -> std::io::Result<()>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        axum::serve(listener, http::router(adapter))
            .with_graceful_shutdown(shutdown)
            .await
    }
}

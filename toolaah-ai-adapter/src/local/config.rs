//! CR-059: the `[local]` table of `ops/qwen/qwen.toml` as a `LocalConfig` for
//! the native, loopback-only llama.cpp server (ops/qwen/README.md).
//!
//! - `url` must be `http://127.0.0.1:<port>` with an explicit port in 1..65535,
//!   no userinfo, and an empty or `/` path. Any other host, `localhost`
//!   included, is refused, so the provider never dials off the host.
//! - `model` must be a non-empty string.

use std::fmt;

use toml::{Table, Value};

use super::LocalConfig;

/// The only host the local server may listen on.
const LOOPBACK: &str = "127.0.0.1";

/// Why `qwen.toml` gave no usable `LocalConfig`; names the key at fault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalConfigError {
    /// `local.url`, `local.model`, `local`, or `config` for the text itself.
    pub key: &'static str,
    /// What is wrong, on one line.
    pub reason: String,
}

impl fmt::Display for LocalConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.key, self.reason)
    }
}

impl std::error::Error for LocalConfigError {}

/// The `LocalConfig` in the TOML text of `ops/qwen/qwen.toml`.
pub fn config_from_toml(text: &str) -> Result<LocalConfig, LocalConfigError> {
    let err = |key, reason: &str| LocalConfigError {
        key,
        reason: reason.to_owned(),
    };
    let table: Table = toml::from_str(text).map_err(|e| {
        let reason = e.message().split_whitespace().collect::<Vec<_>>().join(" ");
        err("config", &format!("not TOML: {reason}"))
    })?;
    let Some(Value::Table(local)) = table.get("local") else {
        return Err(err("local", "missing [local] table"));
    };
    let Some(Value::String(url)) = local.get("url") else {
        return Err(err("local.url", "missing or not a string"));
    };
    let addr = loopback_addr(url).map_err(|reason| err("local.url", reason))?;
    let model = match local.get("model") {
        Some(Value::String(m)) if !m.trim().is_empty() => m.clone(),
        _ => return Err(err("local.model", "missing or empty")),
    };
    Ok(LocalConfig { addr, model })
}

/// `127.0.0.1:<port>` from `http://127.0.0.1:<port>[/]`, or why not.
fn loopback_addr(url: &str) -> Result<String, &'static str> {
    let rest = url
        .strip_prefix("http://")
        .ok_or("scheme must be http://")?;
    let (authority, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    if !path.is_empty() && path != "/" {
        return Err("path must be empty or /");
    }
    loopback_authority(authority)
}

/// `127.0.0.1:<port>` from the bare authority `127.0.0.1:<port>`, or why not.
/// Shared with the address override check in `addr.rs`.
pub(super) fn loopback_authority(authority: &str) -> Result<String, &'static str> {
    if authority.contains('@') {
        return Err("userinfo is not allowed");
    }
    let (host, port) = authority
        .split_once(':')
        .ok_or("an explicit port is required")?;
    if host != LOOPBACK {
        return Err("host must be 127.0.0.1");
    }
    let port = Some(port)
        .filter(|p| p.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|p| p.parse::<u16>().ok())
        .filter(|p| *p != 0)
        .ok_or("port must be in 1..65535")?;
    Ok(format!("{LOOPBACK}:{port}"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn file(url: &str) -> String {
        format!("[local]\nurl = \"{url}\"\nmodel = \"qwen3.5-4b\"\n")
    }

    fn key_of(text: &str) -> &'static str {
        match config_from_toml(text) {
            Ok(cfg) => panic!("accepted {cfg:?}"),
            Err(e) => e.key,
        }
    }

    #[test]
    fn valid_file_gives_loopback_addr_and_model() {
        let cfg = config_from_toml(&file("http://127.0.0.1:18091")).expect("valid");
        assert_eq!(
            cfg,
            LocalConfig {
                addr: "127.0.0.1:18091".to_owned(),
                model: "qwen3.5-4b".to_owned(),
            }
        );
        let slash = config_from_toml(&file("http://127.0.0.1:18091/")).expect("slash");
        assert_eq!(slash.addr, "127.0.0.1:18091");
    }

    #[test]
    fn non_loopback_hosts_are_refused() {
        for url in [
            "http://0.0.0.0:18091",
            "http://192.168.1.5:18091",
            "http://toolaah-qwen:8080",
        ] {
            assert_eq!(key_of(&file(url)), "local.url", "{url}");
        }
    }

    #[test]
    fn localhost_is_refused() {
        assert_eq!(key_of(&file("http://localhost:18091")), "local.url");
    }

    #[test]
    fn port_must_be_explicit_and_in_range() {
        for url in [
            "http://127.0.0.1",
            "http://127.0.0.1/",
            "http://127.0.0.1:",
            "http://127.0.0.1:0",
            "http://127.0.0.1:70000",
            "http://127.0.0.1:+18091",
        ] {
            assert_eq!(key_of(&file(url)), "local.url", "{url}");
        }
    }

    #[test]
    fn https_is_refused() {
        assert_eq!(key_of(&file("https://127.0.0.1:18091")), "local.url");
    }

    #[test]
    fn userinfo_is_refused() {
        assert_eq!(key_of(&file("http://u:p@127.0.0.1:18091")), "local.url");
        assert_eq!(key_of(&file("http://u@127.0.0.1:18091")), "local.url");
    }

    #[test]
    fn path_other_than_root_is_refused() {
        assert_eq!(
            key_of(&file("http://127.0.0.1:18091/completion")),
            "local.url"
        );
    }

    #[test]
    fn missing_local_table_is_refused() {
        assert_eq!(
            key_of("[other]\nurl = \"http://127.0.0.1:18091\"\n"),
            "local"
        );
        assert_eq!(key_of("local = 1\n"), "local");
    }

    #[test]
    fn missing_url_is_refused() {
        assert_eq!(key_of("[local]\nmodel = \"qwen3.5-4b\"\n"), "local.url");
        assert_eq!(key_of("[local]\nurl = 1\nmodel = \"m\"\n"), "local.url");
    }

    #[test]
    fn missing_or_empty_model_is_refused() {
        let url = "url = \"http://127.0.0.1:18091\"";
        assert_eq!(key_of(&format!("[local]\n{url}\n")), "local.model");
        assert_eq!(
            key_of(&format!("[local]\n{url}\nmodel = \"\"\n")),
            "local.model"
        );
        assert_eq!(
            key_of(&format!("[local]\n{url}\nmodel = \"  \"\n")),
            "local.model"
        );
    }

    #[test]
    fn not_toml_is_refused() {
        assert_eq!(key_of("[local\n"), "config");
    }

    #[test]
    fn error_names_the_key() {
        let e = config_from_toml(&file("http://0.0.0.0:18091")).expect_err("refused");
        assert!(e.to_string().starts_with("local.url: "), "{e}");
    }

    #[test]
    fn real_ops_qwen_toml_parses_to_loopback() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../ops/qwen/qwen.toml");
        let text = std::fs::read_to_string(path).expect("ops/qwen/qwen.toml");
        let cfg = config_from_toml(&text).expect("valid");
        assert_eq!(cfg.addr, "127.0.0.1:18091");
        assert!(!cfg.model.is_empty());
    }
}

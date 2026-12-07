//! CR-074: the local step's `host:port`, picked on the first `local` call
//! (CR-083, `lazy.rs`); a chain without `local` never triggers it.
//!
//! Order: the `TOOLAAH_QWEN_ADDR` override, then the compose name if it
//! resolves, then the native loopback listener (ops/qwen/README.md).
//! The override may only be the compose name or `127.0.0.1:<port>` (the
//! loopback rule of `config.rs`), so prompts never go off the host.

use std::ffi::OsStr;
use std::fmt;
use std::net::ToSocketAddrs;

use super::config::loopback_authority;

/// Env var that pins the local step's address.
pub const ADDR_ENV: &str = "TOOLAAH_QWEN_ADDR";
/// `toolaah-qwen` in `deploy/compose.yaml`; resolves only on the compose network.
pub const COMPOSE_ADDR: &str = "toolaah-qwen:8080";
/// The native llama.cpp server (`ops/qwen/qwen.toml`), Linux/WSL and Windows.
pub const NATIVE_ADDR: &str = "127.0.0.1:18091";

/// Why the override was refused. Never carries the value itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalAddrError {
    /// What is wrong, on one line.
    pub reason: &'static str,
}

impl fmt::Display for LocalAddrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason)
    }
}

impl std::error::Error for LocalAddrError {}

/// The local step's `host:port`. `compose_present` is consulted only when
/// there is no override.
pub fn select_addr(
    override_value: Option<&OsStr>,
    compose_present: impl FnOnce() -> bool,
) -> Result<String, LocalAddrError> {
    let Some(value) = override_value else {
        let addr = if compose_present() {
            COMPOSE_ADDR
        } else {
            NATIVE_ADDR
        };
        return Ok(addr.to_owned());
    };
    let err = |reason| LocalAddrError { reason };
    let value = value.to_str().ok_or(err("not UTF-8"))?;
    if value.is_empty() {
        return Err(err("empty"));
    }
    if value == COMPOSE_ADDR {
        return Ok(value.to_owned());
    }
    loopback_authority(value).map_err(err)
}

/// True when `toolaah-qwen` resolves to at least one address.
pub fn compose_present() -> bool {
    resolves(COMPOSE_ADDR)
}

/// One lookup of `addr`; any error counts as not found.
fn resolves(addr: &str) -> bool {
    addr.to_socket_addrs()
        .is_ok_and(|mut found| found.next().is_some())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn never() -> bool {
        panic!("resolver consulted with an override present")
    }

    fn pick(value: &str) -> Result<String, LocalAddrError> {
        select_addr(Some(OsStr::new(value)), never)
    }

    #[test]
    fn no_override_and_compose_present_gives_compose_name() {
        assert_eq!(select_addr(None, || true).unwrap(), "toolaah-qwen:8080");
    }

    #[test]
    fn no_override_and_no_compose_gives_native_loopback() {
        assert_eq!(select_addr(None, || false).unwrap(), "127.0.0.1:18091");
    }

    #[test]
    fn resolver_is_called_once_without_override() {
        let calls = Cell::new(0);
        let _ = select_addr(None, || {
            calls.set(calls.get() + 1);
            false
        });
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn override_accepts_compose_name_and_loopback_without_resolver() {
        for value in ["toolaah-qwen:8080", "127.0.0.1:18091", "127.0.0.1:9000"] {
            assert_eq!(pick(value).unwrap(), value);
        }
        let calls = Cell::new(0);
        let got = select_addr(Some(OsStr::new("127.0.0.1:18091")), || {
            calls.set(calls.get() + 1);
            true
        });
        assert_eq!(got.unwrap(), "127.0.0.1:18091");
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn override_refuses_bad_values() {
        for value in [
            "",
            "localhost:18091",
            "0.0.0.0:18091",
            "192.168.1.5:18091",
            "100.64.0.7:18091",
            "toolaah-qwen:8081",
            "toolaah-qwen",
            "http://127.0.0.1:18091",
            "u@127.0.0.1:18091",
            "127.0.0.1:18091/x",
            "127.0.0.1",
            "127.0.0.1:",
            "127.0.0.1:0",
            "127.0.0.1:70000",
            "127.0.0.1:+18091",
            "[::1]:18091",
        ] {
            assert!(pick(value).is_err(), "accepted {value:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn override_refuses_non_utf8() {
        use std::os::unix::ffi::OsStrExt;
        let value = OsStr::from_bytes(b"127.0.0.1:\xff");
        assert!(select_addr(Some(value), never).is_err());
    }

    #[test]
    fn error_never_echoes_the_value() {
        let e = pick("u:secret@127.0.0.1:18091").expect_err("refused");
        let text = format!("{e} {e:?}");
        assert!(!text.contains("secret") && !text.contains('@'), "{text}");
        assert!(!text.contains('\n'), "{text}");
    }

    #[test]
    fn unresolvable_name_is_not_present() {
        assert!(!resolves("toolaah-qwen.invalid:8080"));
        assert!(!resolves("not a host"));
    }
}

//! M36 e2e stack helpers: the fixed `compose.test.yml` test-stack facts,
//! the `docker compose` up/down commands, and a health wait with typed
//! errors (03-hld-test.md §2).
//!
//! Written by the factory builder under the one-off exception in the
//! Lakshmana ruling 27-11 21:20 (U1.108). Standard library only; nothing
//! here writes a file, creates a directory or spawns a process. Building a
//! command only returns its program and arguments for the caller to run.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use std::fmt;
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpStream};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::thread;
use std::time::Duration;

/// Compose project name of the test stack.
pub const PROJECT: &str = "toolaah-test";
/// Compose file, relative to the repo root (the caller's working directory).
pub const COMPOSE_FILE: &str = "compose.test.yml";
/// Profile that starts only the Postgres pair.
pub const DB_PROFILE: &str = "db";
/// Program every compose command runs.
pub const PROGRAM: &str = "docker";

/// One service of the test stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Service {
    /// Compose service name.
    pub name: &'static str,
    /// Published host address; `None` when the service is not published.
    pub host_addr: Option<SocketAddr>,
    /// HTTP health path; `None` for the Postgres services.
    pub health_path: Option<&'static str>,
}

const fn loopback(port: u16) -> Option<SocketAddr> {
    Some(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)))
}

/// The six services of `compose.test.yml` (03-hld-test.md §2 table).
pub const SERVICES: [Service; 6] = [
    Service {
        name: "toolaah-postgres",
        host_addr: loopback(55432),
        health_path: None,
    },
    Service {
        name: "toolaah-postgres-standby",
        host_addr: None,
        health_path: None,
    },
    Service {
        name: "toolaah-core",
        host_addr: loopback(18080),
        health_path: Some("/readyz"),
    },
    Service {
        name: "toolaah-ai-adapter",
        host_addr: loopback(18081),
        health_path: Some("/healthz"),
    },
    Service {
        name: "toolaah-wa-bridge",
        host_addr: loopback(18082),
        health_path: Some("/healthz"),
    },
    Service {
        name: "toolaah-gowa-stub",
        host_addr: loopback(18083),
        health_path: Some("/healthz"),
    },
];

/// A command to run from the repo root. Building one spawns nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposeCommand {
    pub program: &'static str,
    pub args: Vec<&'static str>,
}

fn compose(tail: &[&'static str]) -> ComposeCommand {
    let mut args = vec!["compose", "-f", COMPOSE_FILE];
    args.extend_from_slice(tail);
    ComposeCommand {
        program: PROGRAM,
        args,
    }
}

/// `docker compose -f compose.test.yml up -d --wait` (full stack).
pub fn up_command() -> ComposeCommand {
    compose(&["up", "-d", "--wait"])
}

/// `docker compose -f compose.test.yml --profile db up -d --wait`.
pub fn up_db_command() -> ComposeCommand {
    compose(&["--profile", DB_PROFILE, "up", "-d", "--wait"])
}

/// `docker compose -f compose.test.yml down -v`.
pub fn down_command() -> ComposeCommand {
    compose(&["down", "-v"])
}

/// Bounded retries for [`wait_healthy`]. No clock is read: the deadline is
/// `attempts` x (`timeout` + `pause`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RetryPolicy {
    pub attempts: NonZeroU32,
    /// Connect, write and read timeout of one attempt.
    pub timeout: Duration,
    /// Sleep between attempts.
    pub pause: Duration,
}

/// Every way the helpers fail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StackError {
    /// Connecting to or talking to the service failed (refused, reset...).
    Connect(ErrorKind),
    /// The connect, write or read timed out.
    Timeout,
    /// The service answered with a status other than 200.
    Status(u16),
    /// The reply was empty or not an HTTP status line.
    Malformed,
    /// Every attempt failed; `last` is the final attempt's error.
    Exhausted {
        attempts: NonZeroU32,
        last: Box<StackError>,
    },
    /// `compose.test.yml` is not at the expected path.
    ComposeFileMissing(PathBuf),
}

impl fmt::Display for StackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Connect(kind) => write!(f, "connection failed: {kind}"),
            Self::Timeout => f.write_str("timed out"),
            Self::Status(code) => write!(f, "health check returned status {code}"),
            Self::Malformed => f.write_str("empty or malformed HTTP reply"),
            Self::Exhausted { attempts, last } => {
                write!(f, "not healthy after {attempts} attempts: {last}")
            }
            Self::ComposeFileMissing(path) => {
                write!(f, "compose file missing: {}", path.display())
            }
        }
    }
}

impl std::error::Error for StackError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Exhausted { last, .. } => Some(last.as_ref()),
            _ => None,
        }
    }
}

impl From<io::Error> for StackError {
    fn from(err: io::Error) -> Self {
        match err.kind() {
            ErrorKind::TimedOut | ErrorKind::WouldBlock => Self::Timeout,
            kind => Self::Connect(kind),
        }
    }
}

/// The test stack rooted at a repo checkout.
// `impl toolaah_ports::E2e for Stack {}` is deferred until `toolaah-e2e`
// may depend on `toolaah-ports`; this type holds nothing that blocks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stack {
    root: PathBuf,
}

impl Stack {
    pub fn new(repo_root: PathBuf) -> Self {
        Self { root: repo_root }
    }

    /// Path of `compose.test.yml` under the root, if it exists. Reads only.
    pub fn compose_file(&self) -> Result<PathBuf, StackError> {
        let path = self.root.join(COMPOSE_FILE);
        if path.is_file() {
            Ok(path)
        } else {
            Err(StackError::ComposeFileMissing(path))
        }
    }

    /// Waits for every published service with a health path.
    pub fn wait_all(&self, policy: &RetryPolicy) -> Result<(), StackError> {
        for svc in &SERVICES {
            if let (Some(addr), Some(path)) = (svc.host_addr, svc.health_path) {
                wait_healthy(addr, path, policy)?;
            }
        }
        Ok(())
    }
}

/// Polls `GET <path>` on `addr` until it returns 200 or the attempts run out.
pub fn wait_healthy(addr: SocketAddr, path: &str, policy: &RetryPolicy) -> Result<(), StackError> {
    let mut attempt = 1;
    loop {
        let last = match probe(addr, path, policy.timeout) {
            Ok(()) => return Ok(()),
            Err(err) => err,
        };
        if attempt >= policy.attempts.get() {
            return Err(StackError::Exhausted {
                attempts: policy.attempts,
                last: Box::new(last),
            });
        }
        attempt += 1;
        thread::sleep(policy.pause);
    }
}

/// One health request; `Ok` only for status 200.
fn probe(addr: SocketAddr, path: &str, timeout: Duration) -> Result<(), StackError> {
    let mut stream = TcpStream::connect_timeout(&addr, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )?;
    let mut line = String::new();
    BufReader::new(stream.take(1024)).read_line(&mut line)?;
    match status_code(&line) {
        Some(200) => Ok(()),
        Some(code) => Err(StackError::Status(code)),
        None => Err(StackError::Malformed),
    }
}

/// The code from a status line such as `HTTP/1.1 200 OK`.
fn status_code(line: &str) -> Option<u16> {
    let mut parts = line.split_whitespace();
    let version = parts.next()?;
    let code = parts.next()?;
    if !version.starts_with("HTTP/") || code.len() != 3 {
        return None;
    }
    code.parse().ok()
}

#[cfg(test)]
mod tests;

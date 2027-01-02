#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use super::*;
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

fn local(port: u16) -> Option<SocketAddr> {
    Some(SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)))
}

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn repo_root() -> PathBuf {
    crate_dir().join("..").join("..")
}

fn policy(attempts: u32, timeout_ms: u64) -> RetryPolicy {
    RetryPolicy {
        attempts: NonZeroU32::new(attempts).unwrap(),
        timeout: Duration::from_millis(timeout_ms),
        pause: Duration::from_millis(20),
    }
}

fn assert_send_sync<T: Send + Sync>() {}

/// Binds an ephemeral loopback port and answers one request per connection
/// with `reply`, after reading the request head. Returns the bound address.
fn fake(reply: &'static str, conns: usize) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming().take(conns) {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap() > 0 {
                if line == "\r\n" {
                    break;
                }
                line.clear();
            }
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    addr
}

/// Every file path under `dir` (recursive); empty when `dir` is missing.
fn tree(dir: &Path) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            out.extend(tree(&path));
        }
        out.insert(path);
    }
    out
}

/// The temp dir is shared with every other process on the host, so only
/// entries this module could have named are compared there.
fn temp_entries() -> BTreeSet<PathBuf> {
    std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy();
            name.contains("toolaah") || name.contains("stack") || name.contains("compose")
        })
        .collect()
}

fn snapshot() -> (BTreeSet<PathBuf>, BTreeSet<PathBuf>, BTreeSet<PathBuf>) {
    (
        tree(&crate_dir()),
        temp_entries(),
        tree(&repo_root().join("evidence").join("U1.108")),
    )
}

fn exhausted_cause(err: StackError) -> StackError {
    match err {
        StackError::Exhausted { last, .. } => *last,
        other => panic!("expected Exhausted, got {other:?}"),
    }
}

#[test]
fn at_nfr_4_a() {
    assert_eq!(PROJECT, "toolaah-test");
    assert_eq!(COMPOSE_FILE, "compose.test.yml");
    assert_eq!(DB_PROFILE, "db");

    let up = up_command();
    assert_eq!(up.program, "docker");
    assert_eq!(
        up.args,
        ["compose", "-f", "compose.test.yml", "up", "-d", "--wait"]
    );
    let up_db = up_db_command();
    assert_eq!(up_db.program, "docker");
    assert_eq!(
        up_db.args,
        [
            "compose",
            "-f",
            "compose.test.yml",
            "--profile",
            "db",
            "up",
            "-d",
            "--wait"
        ]
    );
    let down = down_command();
    assert_eq!(down.program, "docker");
    assert_eq!(
        down.args,
        ["compose", "-f", "compose.test.yml", "down", "-v"]
    );

    let expected = [
        ("toolaah-postgres", local(55432), None),
        ("toolaah-postgres-standby", None, None),
        ("toolaah-core", local(18080), Some("/readyz")),
        ("toolaah-ai-adapter", local(18081), Some("/healthz")),
        ("toolaah-wa-bridge", local(18082), Some("/healthz")),
        ("toolaah-gowa-stub", local(18083), Some("/healthz")),
    ];
    assert_eq!(SERVICES.len(), expected.len());
    for (svc, (name, addr, path)) in SERVICES.iter().zip(expected) {
        assert_eq!(svc.name, name);
        assert_eq!(svc.host_addr, addr, "{name} host address");
        assert_eq!(svc.health_path, path, "{name} health path");
    }
}

#[test]
fn stack_implements_port_against_mock() {
    assert_send_sync::<Stack>();
    assert_send_sync::<StackError>();

    let addr = fake("HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n", 1);
    assert_eq!(wait_healthy(addr, "/readyz", &policy(3, 500)), Ok(()));
}

#[test]
fn stack_errors_typed_zero_writes() {
    let before = snapshot();

    // (a) Bound, then dropped: nothing listens, so the connect is refused.
    let closed = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap()
    };
    // Windows reports a refused loopback connect after about 2 s (CR-225).
    #[cfg(windows)]
    let refused = policy(2, 5000);
    #[cfg(not(windows))]
    let refused = policy(2, 1000);
    let err = wait_healthy(closed, "/readyz", &refused).unwrap_err();
    assert!(
        matches!(&err, StackError::Exhausted { attempts, .. } if attempts.get() == 2),
        "{err:?}"
    );
    assert_eq!(
        exhausted_cause(err),
        StackError::Connect(std::io::ErrorKind::ConnectionRefused)
    );

    // (b) A non-200 reply carries its code.
    let addr = fake("HTTP/1.1 503 Service Unavailable\r\n\r\n", 2);
    let err = wait_healthy(addr, "/healthz", &policy(2, 500)).unwrap_err();
    assert_eq!(exhausted_cause(err), StackError::Status(503));

    // (c) Accepts and never replies: the per-attempt read timeout fires.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let held = thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        thread::sleep(Duration::from_millis(800));
        drop(stream);
    });
    let err = wait_healthy(addr, "/healthz", &policy(1, 200)).unwrap_err();
    assert_eq!(exhausted_cause(err), StackError::Timeout);
    held.join().unwrap();

    // A reply that is not an HTTP status line is malformed.
    let addr = fake("hello\r\n\r\n", 1);
    let err = wait_healthy(addr, "/healthz", &policy(1, 500)).unwrap_err();
    assert_eq!(exhausted_cause(err), StackError::Malformed);

    // A missing compose file is typed too, and looking for it writes nothing.
    let nowhere = Stack::new(crate_dir().join("stack"));
    assert!(matches!(
        nowhere.compose_file(),
        Err(StackError::ComposeFileMissing(_))
    ));

    assert_eq!(before, snapshot(), "an error path wrote a file");
}

#[test]
fn stack_live_up_wait() {
    let stack = Stack::new(repo_root());
    match stack.compose_file() {
        Err(StackError::ComposeFileMissing(path)) => {
            println!(
                "skipped: compose.test.yml not on main yet (U1.108 ruling 27-11 21:20): {}",
                path.display()
            );
        }
        Err(other) => panic!("unexpected error: {other}"),
        Ok(path) => println!(
            "{} found; run `docker compose -f compose.test.yml up -d --wait`, then \
             `cargo test -p toolaah-e2e stack_live_health -- --ignored`",
            path.display()
        ),
    }
}

/// Live check against a stack that is already up. Ignored: CI runs no
/// Docker until `compose.test.yml` lands.
#[test]
#[ignore = "needs `docker compose -f compose.test.yml up -d --wait` first"]
fn stack_live_health() {
    let stack = Stack::new(repo_root());
    stack.compose_file().unwrap();
    stack.wait_all(&policy(30, 2000)).unwrap();
}

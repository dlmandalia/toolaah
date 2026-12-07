//! CR-083 (ADR-025): with no `TOOLAAH_QWEN_ADDR` and no Qwen, the binary
//! starts, answers `/healthz`, and a chain of the two cloud steps (the
//! go-live default) ends `exhausted` when both fail.
#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

/// Read timeout of one request.
const WAIT: Duration = Duration::from_secs(30);
/// `/healthz` polls, 50 ms apart (~30 s), as in `qwen_addr.rs`.
const POLLS: u32 = 600;

/// Kills the child on drop, so a failed assert never leaves it serving.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A free loopback port: bound, read, then released for the binary.
fn free_port() -> u16 {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    l.local_addr().expect("addr").port()
}

/// A fresh temp dir holding `site.toml` on `port`, an empty `prompts/` and
/// an empty `bin/` for `PATH`.
fn site_dir(port: u16) -> (PathBuf, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("cr083-{}-absent", std::process::id()));
    let prompts = dir.join("prompts");
    let bin = dir.join("bin");
    std::fs::create_dir_all(&prompts).expect("mkdir prompts");
    std::fs::create_dir_all(&bin).expect("mkdir bin");
    let config = dir.join("site.toml");
    std::fs::write(&config, format!("[http]\nport = {port}\n")).expect("write site.toml");
    (config, prompts, bin)
}

/// Sends one raw HTTP/1.1 request; `None` when the server is not up yet.
fn send(addr: SocketAddr, method: &str, path: &str, body: &[u8]) -> Option<(u16, String)> {
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(1)).ok()?;
    stream.set_read_timeout(Some(WAIT)).ok()?;
    let mut req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    req.extend_from_slice(body);
    stream.write_all(&req).ok()?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).ok()?;
    let text = String::from_utf8_lossy(&raw);
    let (head, body) = text.split_once("\r\n\r\n")?;
    let status = head
        .lines()
        .next()?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    Some((status, body.to_owned()))
}

#[test]
fn starts_and_serves_with_qwen_absent() {
    let port = free_port();
    let (config, prompts, bin) = site_dir(port);
    let child = Command::new(env!("CARGO_BIN_EXE_toolaah-ai-adapter"))
        .arg("--config")
        .arg(&config)
        .arg("--prompts")
        .arg(&prompts)
        .env_remove("TOOLAAH_QWEN_ADDR")
        .env("PATH", &bin)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("run binary");
    let mut child = Running(child);
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));

    let mut polls = 0;
    let health = loop {
        if let Some(reply) = send(addr, "GET", "/healthz", b"") {
            break reply;
        }
        if let Some(status) = child.0.try_wait().expect("wait") {
            panic!("binary exited at start-up: {status}");
        }
        polls += 1;
        assert!(polls <= POLLS, "no /healthz answer after ~30 s");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(health.0, 200, "{}", health.1);

    let body = json!({
        "job": "wa_intent",
        "prompt_ver": "v1",
        "schema_ver": "v1",
        "input": {"text": "buy 1 kg"},
        "ctx": {},
        "chain": [
            {"provider": "openai:gpt-6-luna", "cap_ms": 3000},
            {"provider": "claude:haiku", "cap_ms": null}
        ],
        "claim_key": "msg-1",
        "attempt_id": 1,
        "cloud_window_ms": 5450,
        "local_deadline_ms": 12000
    });
    let body = serde_json::to_vec(&body).expect("encode");
    let (status, reply) = send(addr, "POST", "/v1/extract", &body).expect("extract reply");
    assert_eq!(status, 200, "{reply}");
    let reply: Value = serde_json::from_str(&reply).expect("json body");
    assert_eq!(reply["status"], "exhausted", "{reply}");
    let attempts = reply["attempts"].as_array().expect("attempts");
    assert_eq!(attempts.len(), 2, "{reply}");
    assert!(attempts.iter().all(|a| a["provider"] != "local"), "{reply}");

    assert!(child.0.try_wait().expect("wait").is_none(), "binary exited");
}

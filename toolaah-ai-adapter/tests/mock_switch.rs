//! CR-171 (M29, 03-hld-test §2–3): the binary's `--mock-fixtures <dir>`
//! switch. With it the binary serves only the `mock` steps from `<dir>` and
//! warms no vendor CLI; without it a mock chain entry is refused with the
//! `check_chain_role` text. `PATH` is an empty dir, so no CLI can start.
#![forbid(unsafe_code)]

use std::fs::File;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use serde_json::{Value, json};

/// Read timeout of one request.
const WAIT: Duration = Duration::from_secs(30);
/// `/healthz` polls, 50 ms apart (~30 s), as in `qwen_absent.rs`.
const POLLS: u32 = 600;
/// GC-04a, a cloud-path golden body (`tests/golden/booking/gc-04a.json`).
const GC_04A: &str = "1 peti 163700 -200 Usha";
/// Its key in `tests/ai-fixtures/wa_intent.keys.jsonl` (`prompt_ver` `p1`).
const GC_04A_KEY: &str = "94dde480a27bf26f839337c4f072569fb588c3040c7601a18360fbe57d606077";

/// Kills the child on drop, so a failed assert never leaves it serving.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The repo's committed fixture corpus, the one the test stack mounts.
fn ai_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../tests/ai-fixtures")
}

/// A free loopback port: bound, read, then released for the binary.
fn free_port() -> u16 {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("bind");
    l.local_addr().expect("addr").port()
}

/// A fresh temp dir holding `site.toml` on `port`, an empty `prompts/` and
/// an empty `bin/` for `PATH`.
fn site_dir(name: &str, port: u16) -> (PathBuf, PathBuf, PathBuf, PathBuf) {
    let dir = std::env::temp_dir().join(format!("cr171-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let prompts = dir.join("prompts");
    let bin = dir.join("bin");
    std::fs::create_dir_all(&prompts).expect("mkdir prompts");
    std::fs::create_dir_all(&bin).expect("mkdir bin");
    let config = dir.join("site.toml");
    std::fs::write(&config, format!("[http]\nport = {port}\n")).expect("write site.toml");
    (dir, config, prompts, bin)
}

/// A started binary, its address and the file its stderr goes to.
struct Server {
    child: Running,
    addr: SocketAddr,
    stderr: PathBuf,
}

impl Server {
    /// Starts the binary with `--mock-fixtures <fixtures>` when given, and
    /// waits for `/healthz`.
    fn start(name: &str, fixtures: Option<&Path>) -> Server {
        let port = free_port();
        let (dir, config, prompts, bin) = site_dir(name, port);
        let stderr = dir.join("stderr.log");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_toolaah-ai-adapter"));
        cmd.arg("--config")
            .arg(&config)
            .arg("--prompts")
            .arg(&prompts);
        if let Some(fixtures) = fixtures {
            cmd.arg("--mock-fixtures").arg(fixtures);
        }
        let child = cmd
            .env_remove("TOOLAAH_QWEN_ADDR")
            .env("PATH", &bin)
            .stdout(Stdio::null())
            .stderr(File::create(&stderr).expect("stderr file"))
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
                let err = std::fs::read_to_string(&stderr).unwrap_or_default();
                panic!("binary exited at start-up: {status}: {err}");
            }
            polls += 1;
            assert!(polls <= POLLS, "no /healthz answer after ~30 s");
            std::thread::sleep(Duration::from_millis(50));
        };
        assert_eq!(health.0, 200, "{}", health.1);
        Server {
            child,
            addr,
            stderr,
        }
    }

    /// Posts a `wa_intent` extract of `text` over `chain`.
    fn extract(&self, text: &str, chain: Value) -> (u16, Value) {
        let body = json!({
            "job": "wa_intent",
            "prompt_ver": "p1",
            "schema_ver": "v1",
            "input": {"text": text},
            "ctx": {},
            "chain": chain,
            "claim_key": "msg-1",
            "attempt_id": 1,
            "cloud_window_ms": 5450,
            "local_deadline_ms": 12000
        });
        let body = serde_json::to_vec(&body).expect("encode");
        let (status, reply) = send(self.addr, "POST", "/v1/extract", &body).expect("reply");
        let reply = serde_json::from_str(&reply).expect("json body");
        (status, reply)
    }

    /// Stops the binary and returns what it wrote to stderr.
    fn stop(mut self) -> String {
        let _ = self.child.0.kill();
        let _ = self.child.0.wait();
        std::fs::read_to_string(&self.stderr).expect("read stderr")
    }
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

/// Asserts a 422 VALIDATION problem whose detail is `detail`.
fn assert_validation(status: u16, problem: &Value, detail: &str) {
    assert_eq!(status, 422, "{problem}");
    assert_eq!(problem["code"], "VALIDATION", "{problem}");
    assert_eq!(problem["code_num"], 1001, "{problem}");
    assert_eq!(problem["detail"], detail, "{problem}");
}

/// (a) Without the flag a mock entry is refused with the role text.
#[test]
fn without_flag_mock_is_refused() {
    let server = Server::start("noflag", None);
    for name in ["mock", "mock:ok", " MOCK:limit "] {
        let (status, problem) = server.extract(GC_04A, json!([{"provider": name, "cap_ms": null}]));
        assert_validation(
            status,
            &problem,
            &format!("provider {name:?} is allowed only in the test role"),
        );
    }
    let (status, problem) = server.extract(
        GC_04A,
        json!([
            {"provider": "openai:gpt-6-luna", "cap_ms": 3000},
            {"provider": "mock", "cap_ms": null}
        ]),
    );
    assert_validation(
        status,
        &problem,
        "provider \"mock\" is allowed only in the test role",
    );
}

/// (b) A fixture hit answers `ok` with the fixture's `json`; (g) no warm-up.
#[test]
fn with_flag_fixture_hit_is_ok() {
    let fixtures = ai_fixtures();
    let file = fixtures
        .join("wa_intent")
        .join(format!("{GC_04A_KEY}.json"));
    let fixture: Value =
        serde_json::from_str(&std::fs::read_to_string(&file).expect("fixture")).expect("json");
    let server = Server::start("hit", Some(&fixtures));
    let (status, reply) = server.extract(GC_04A, json!([{"provider": "mock", "cap_ms": null}]));
    assert_eq!(status, 200, "{reply}");
    assert_eq!(reply["status"], "ok", "{reply}");
    assert_eq!(reply["provider"], "mock", "{reply}");
    assert_eq!(reply["model"], "mock", "{reply}");
    assert_eq!(reply["json"], fixture["json"], "{reply}");
    assert_eq!(reply["attempts"][0]["outcome"], "ok", "{reply}");
    let stderr = server.stop();
    assert!(!stderr.contains("warm-up"), "{stderr}");
}

/// (c) An input with no fixture ends `exhausted` / `invalid`.
#[test]
fn with_flag_missing_key_is_invalid() {
    let server = Server::start("miss", Some(&ai_fixtures()));
    let (status, reply) = server.extract(
        "no fixture has this text",
        json!([{"provider": "mock", "cap_ms": null}]),
    );
    assert_eq!(status, 200, "{reply}");
    assert_eq!(reply["status"], "exhausted", "{reply}");
    assert_eq!(reply["attempts"][0]["outcome"], "invalid", "{reply}");
    let stderr = server.stop();
    assert!(!stderr.contains("warm-up"), "{stderr}");
}

/// (d) A forced name gives its outcome.
#[test]
fn with_flag_forced_limit() {
    let server = Server::start("limit", Some(&ai_fixtures()));
    let (status, reply) =
        server.extract(GC_04A, json!([{"provider": "mock:limit", "cap_ms": null}]));
    assert_eq!(status, 200, "{reply}");
    assert_eq!(reply["status"], "exhausted", "{reply}");
    assert_eq!(reply["attempts"][0]["provider"], "mock:limit", "{reply}");
    assert_eq!(reply["attempts"][0]["outcome"], "limit", "{reply}");
    let stderr = server.stop();
    assert!(!stderr.contains("warm-up"), "{stderr}");
}

/// (e) With the flag the real steps are not registered; (g) no warm-up.
#[test]
fn with_flag_real_steps_are_unknown() {
    let server = Server::start("real", Some(&ai_fixtures()));
    for name in ["openai:gpt-6-luna", "claude:haiku", "local"] {
        let (status, problem) = server.extract(GC_04A, json!([{"provider": name, "cap_ms": null}]));
        assert_validation(status, &problem, &format!("unknown provider {name:?}"));
    }
    let stderr = server.stop();
    assert!(!stderr.contains("warm-up"), "{stderr}");
}

/// (f) A missing fixture root is exit 2 with one stderr line, before binding.
#[test]
fn with_flag_missing_root_exits_2() {
    let port = free_port();
    let (dir, config, prompts, bin) = site_dir("noroot", port);
    let missing = dir.join("no-such-fixtures");
    let mut child = Command::new(env!("CARGO_BIN_EXE_toolaah-ai-adapter"))
        .arg("--config")
        .arg(&config)
        .arg("--prompts")
        .arg(&prompts)
        .arg("--mock-fixtures")
        .arg(&missing)
        .env_remove("TOOLAAH_QWEN_ADDR")
        .env("PATH", &bin)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run binary");
    // A binary that accepted the root would serve forever; stop it instead of hanging.
    let mut polls = 0;
    while child.try_wait().expect("wait").is_none() {
        polls += 1;
        if polls > POLLS {
            let _ = child.kill();
            let _ = child.wait();
            panic!("binary still running after ~30 s: missing root accepted");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let out = child.wait_with_output().expect("output");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(
        lines,
        [format!(
            "toolaah-ai-adapter: mock fixtures root {} does not exist",
            missing.display()
        )],
        "{stderr}"
    );
}

/// The flag is taken at most once and needs a value; `USAGE` names it.
#[test]
fn flag_usage_errors() {
    let fixtures = ai_fixtures();
    let cases: [Vec<&std::ffi::OsStr>; 2] = [
        vec![
            "--mock-fixtures".as_ref(),
            fixtures.as_os_str(),
            "--mock-fixtures".as_ref(),
            fixtures.as_os_str(),
        ],
        vec!["--mock-fixtures".as_ref()],
    ];
    for args in cases {
        let out = Command::new(env!("CARGO_BIN_EXE_toolaah-ai-adapter"))
            .args(&args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .output()
            .expect("run binary");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{args:?}: {stderr}");
        assert_eq!(
            stderr.trim_end(),
            "usage: toolaah-ai-adapter [--config <site.toml>] [--prompts <dir>] \
             [--mock-fixtures <dir>]",
            "{args:?}"
        );
    }
}

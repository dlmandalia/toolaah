//! The core native probe (R6; AC 2): `toolaah-core-bin --healthcheck`,
//! built into its own target dir and run inside `unshare -rn` so it has a
//! private loopback with a scripted server on 127.0.0.1:8080. The host's
//! port 8080 is never touched.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods // the build and the probe use wall-clock timeouts
)]

use super::support::*;
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;

/// Server modes of the netns driver (my own script, written to a temp dir).
const DRIVER: &str = r#"
import json, os, socket, subprocess, sys, tempfile, threading, time
binp, mode = sys.argv[1], sys.argv[2]
extra = sys.argv[3:]
seen = []
def reply(code, reason):
    return ("HTTP/1.1 %d %s\r\nContent-Length: 0\r\nConnection: close\r\n\r\n" % (code, reason)).encode()
def handle(c):
    c.settimeout(8)
    data = b""
    try:
        while b"\r\n\r\n" not in data and len(data) < 65536:
            b = c.recv(4096)
            if not b:
                break
            data += b
    except Exception:
        pass
    seen.append(data.decode("latin-1"))
    first = data.split(b"\r\n", 1)[0].decode("latin-1").split(" ")
    is_ready = len(first) >= 3 and first[0] == "GET" and first[1] == "/readyz"
    try:
        if mode == "ok200":
            c.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok" if is_ready else reply(404, "Not Found"))
        elif mode == "s503":
            c.sendall(reply(503, "Service Unavailable"))
        elif mode == "s204":
            c.sendall(reply(204, "No Content"))
        elif mode == "s404":
            c.sendall(reply(404, "Not Found"))
        elif mode == "garbage":
            c.sendall(b"SSH-2.0-OpenSSH_9.0\r\n\r\n\x00\xff")
        elif mode == "silent":
            time.sleep(7)
        elif mode == "close":
            pass
    finally:
        try:
            c.close()
        except Exception:
            pass
if mode != "refused":
    port = 8081 if mode == "otherport" else 8080
    srv = socket.socket()
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", port))
    srv.listen(16)
    def serve():
        while True:
            try:
                c, _ = srv.accept()
            except OSError:
                return
            threading.Thread(target=handle, args=(c,), daemon=True).start()
    threading.Thread(target=serve, daemon=True).start()
    if mode == "otherport":
        mode = "ok200"
cwd = tempfile.mkdtemp()
t = time.monotonic()
try:
    p = subprocess.run([binp, "--healthcheck"] + extra, env={}, cwd=cwd, stdin=subprocess.DEVNULL,
                       capture_output=True, timeout=30)
    code, out, err = p.returncode, p.stdout.decode("utf-8", "replace"), p.stderr.decode("utf-8", "replace")
except subprocess.TimeoutExpired:
    code, out, err = None, "", "(probe hung > 30 s)"
el = time.monotonic() - t
time.sleep(0.2)
print(json.dumps({"code": code, "stdout": out, "stderr": err, "elapsed": el, "seen": seen}))
"#;

fn probe_bin() -> &'static PathBuf {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let td = std::env::var("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| repo_root().join("target"))
            .join("hc214-probe");
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let mut c = Command::new(cargo);
        c.args(["build", "-p", "toolaah-core-bin", "--target-dir"])
            .arg(&td)
            .current_dir(repo_root());
        let r = run_cmd(c, 3600);
        assert!(r.ok(), "cargo build -p toolaah-core-bin failed\n{}", r.show());
        let bin = td.join("debug").join("toolaah-core-bin");
        assert!(bin.is_file(), "no toolaah-core-bin binary at {}", bin.display());
        bin
    })
}

struct Probe {
    code: Option<i64>,
    stderr: String,
    elapsed: f64,
    seen: Vec<String>,
    raw: String,
}

fn probe(mode: &str, extra: &[&str]) -> Probe {
    let bin = probe_bin();
    let t = Tmp::new("probe");
    let drv = t.path().join("driver.py");
    fs::write(&drv, DRIVER).unwrap();
    let mut c = Command::new("unshare");
    c.args(["-rn", "sh", "-c", "ip link set lo up && exec python3 -I \"$@\"", "sh"])
        .arg(&drv)
        .arg(bin)
        .arg(mode)
        .args(extra);
    let r = run_cmd(c, 90);
    assert!(
        r.ok(),
        "the unshare -rn driver must run (user and net namespaces, ip, python3)\n{}",
        r.show()
    );
    let v: Value = serde_json::from_str(r.stdout.trim()).expect("driver json");
    Probe {
        code: v["code"].as_i64(),
        stderr: v["stderr"].as_str().unwrap_or("").to_string(),
        elapsed: v["elapsed"].as_f64().unwrap_or(99.0),
        seen: v["seen"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
            .unwrap_or_default(),
        raw: r.stdout,
    }
}

fn assert_fail_line(p: &Probe, case: &str) {
    assert_eq!(p.code, Some(1), "{case}: --healthcheck must exit 1\n{}", p.raw);
    let lines: Vec<&str> = p.stderr.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 1, "{case}: exactly one stderr line\n{}", p.raw);
    let reason = lines[0].strip_prefix("toolaah-core-bin: healthcheck: ").unwrap_or("");
    assert!(
        !reason.trim().is_empty(),
        "{case}: the line must be `toolaah-core-bin: healthcheck: <reason>`\n{}",
        p.raw
    );
}

/// c01 (R6; AC 2): 200 exits 0 after exactly one `GET /readyz`; 503, 204,
/// 404, refused, a server on another port, garbage, an immediate close and
/// a silent server each exit 1 with one reason line, within the 1 s
/// timeout plus slack. Extra arguments are refused. The probe runs with an
/// empty environment from an empty dir. The usage text names it.
#[test]
#[ignore = "builds toolaah-core-bin; needs unshare -rn"]
fn c01_core_probe_readyz_status() {
    let ok = probe("ok200", &[]);
    assert_eq!(ok.code, Some(0), "200 must exit 0\n{}", ok.raw);
    assert_eq!(ok.seen.len(), 1, "exactly one request\n{}", ok.raw);
    let first = ok.seen[0].lines().next().unwrap_or("");
    assert!(
        first == "GET /readyz HTTP/1.1" || first == "GET /readyz HTTP/1.0",
        "the request must be GET /readyz, got {first:?}"
    );
    for mode in ["s503", "s204", "s404", "refused", "otherport", "garbage", "close", "silent"] {
        let p = probe(mode, &[]);
        assert_fail_line(&p, mode);
        assert!(p.elapsed < 4.0, "{mode}: the probe must give up within ~1 s (took {:.2}s)", p.elapsed);
    }
    for extra in [&["extra"][..], &["--config", "/nonexistent/site.toml"][..]] {
        let p = probe("ok200", extra);
        assert!(
            p.code.is_some() && p.code != Some(0),
            "--healthcheck {extra:?} takes no other argument and must not exit 0\n{}",
            p.raw
        );
    }
    let mut c = Command::new(probe_bin());
    c.arg("--bogus").env_clear();
    let r = run_cmd(c, 30);
    assert_eq!(r.code, Some(2), "--bogus is a usage error\n{}", r.show());
    assert!(r.all().contains("--healthcheck"), "the usage text must add --healthcheck\n{}", r.show());
}

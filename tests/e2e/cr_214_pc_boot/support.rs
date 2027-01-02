//! Shared helpers for the CR-214 holdout: repo paths, temp dirs, process
//! runs with a timeout, git, and a Compose file read as JSON (PyYAML) with
//! small accessors that accept both the short and the long Compose syntax.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods, // harness timeouts and unique names use the wall clock
    dead_code
)]

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

pub const COMPOSE: &str = "deploy/compose.pc-only.yaml";
pub const PG: &str = "toolaah-postgres";
pub const CORE: &str = "toolaah-core";
pub const BRIDGE: &str = "toolaah-wa-bridge";
pub const INIT: &str = "toolaah-secrets-init";
pub const CORE_VOL: &str = "core-secrets";
pub const BRIDGE_VOL: &str = "bridge-secrets";

/// The five secrets `toolaah-secrets-init` copies for core (R14).
pub const CORE_SECRETS: &[&str] = &[
    "core_bridge_token",
    "pg_app_password",
    "pg_mon_password",
    "sheets_sa.json",
    "smtp_password",
];

pub const NEW_HBA: &str = "host all postgres 172.31.101.0/24 scram-sha-256";

pub fn repo_root() -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    fs::canonicalize(&p).unwrap_or(p)
}

/// A repo file as text with `\r\n` folded to `\n`. Panics naming the file.
pub fn read_repo(rel: &str) -> String {
    let path = repo_root().join(rel);
    let raw = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{rel} must exist and be UTF-8 text: {e}"));
    raw.replace("\r\n", "\n")
}

/// Whitespace runs folded to one space.
pub fn flat(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A temp dir removed on drop. Unique per process and call.
pub struct Tmp(pub PathBuf);

impl Tmp {
    pub fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("hc214-{tag}-{}-{}", std::process::id(), uniq()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn uniq() -> u32 {
    static N: AtomicU32 = AtomicU32::new(0);
    N.fetch_add(1, Ordering::SeqCst)
}

/// A random-enough hex token (time, pid, counter).
pub fn token() -> String {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{:x}{:x}{:x}", t & 0xffff_ffff, std::process::id(), uniq())
}

/// The result of one process run.
#[derive(Debug, Clone)]
pub struct Run {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

impl Run {
    pub fn show(&self) -> String {
        format!(
            "exit {:?}{}\n--- stdout\n{}\n--- stderr\n{}",
            self.code,
            if self.timed_out { " (timed out)" } else { "" },
            self.stdout,
            self.stderr
        )
    }
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }
    pub fn all(&self) -> String {
        format!("{}\n{}", self.stdout, self.stderr)
    }
}

/// Runs a prepared command with stdin closed, killing it after `secs`.
pub fn run_cmd(mut cmd: Command, secs: u64) -> Run {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().expect("spawn");
    let mut so = child.stdout.take().unwrap();
    let mut se = child.stderr.take().unwrap();
    let to = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = so.read_to_end(&mut s);
        String::from_utf8_lossy(&s).into_owned()
    });
    let te = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = se.read_to_end(&mut s);
        String::from_utf8_lossy(&s).into_owned()
    });
    let start = Instant::now();
    let mut timed_out = false;
    let status = loop {
        if let Some(st) = child.try_wait().unwrap() {
            break st;
        }
        if start.elapsed() > Duration::from_secs(secs) {
            timed_out = true;
            let _ = child.kill();
            break child.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    Run {
        code: status.code(),
        stdout: to.join().unwrap(),
        stderr: te.join().unwrap(),
        timed_out,
    }
}

/// `bash <script> args...` from `cwd`.
pub fn bash_in(cwd: &Path, script: &str, args: &[&str], secs: u64) -> Run {
    let mut c = Command::new("bash");
    c.arg(script).args(args).current_dir(cwd);
    run_cmd(c, secs)
}

/// `bash <repo>/<rel> args...` from the repo root.
pub fn bash_repo(rel: &str, args: &[&str], secs: u64) -> Run {
    bash_in(&repo_root(), rel, args, secs)
}

/// `git -C <dir> <args>`; stdout. Panics on failure.
pub fn git_in(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("git must be on PATH");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

pub fn git(args: &[&str]) -> String {
    git_in(&repo_root(), args)
}

/// The fixed historical CR-214 change (CR-216): PR #1008's merge
/// `fc9aa14b` has first parent `HIST_BASE` (main before CR-214) and second
/// parent `HIST_END` (the CR-214 branch tip). The s* tests measure CR-214
/// against these two, so they give the same answer on every branch.
pub const HIST_BASE: &str = "73e80b75e5bcc0c395079681c6a0f9f472b2e81f";
pub const HIST_END: &str = "a76a6b8af78ea8958296ca1c8caa5c0ca1b2fdb4";

/// Fails (never skips) when a historical commit is not in this clone.
pub fn require_commit(sha: &str) {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo_root())
        .args(["cat-file", "-e", &format!("{sha}^{{commit}}")])
        .output()
        .expect("git must be on PATH");
    assert!(
        out.status.success(),
        "historical CR-214 commit {sha} is missing from this clone (shallow clone?); \
         fetch full history (e.g. `git fetch --unshallow origin`) and rerun. \
         This test does not skip. git said: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
}

/// Main before CR-214 (`HIST_BASE`).
pub fn base() -> String {
    require_commit(HIST_BASE);
    HIST_BASE.to_string()
}

/// A file as it was at `base()`.
pub fn at_base(rel: &str) -> String {
    git(&["show", &format!("{}:{rel}", base())])
}

/// YAML text to JSON through `python3 -I` and PyYAML `safe_load`.
pub fn yaml_to_json(yaml: &str) -> Value {
    let t = Tmp::new("yaml");
    let f = t.path().join("in.yaml");
    fs::write(&f, yaml).unwrap();
    let mut c = Command::new("python3");
    c.args([
        "-I",
        "-B",
        "-c",
        "import sys,json,yaml\nprint(json.dumps(yaml.safe_load(open(sys.argv[1],encoding='utf-8'))))",
    ])
    .arg(&f);
    let r = run_cmd(c, 60);
    assert!(
        r.ok(),
        "python3 with PyYAML must parse the Compose file\n{}",
        r.show()
    );
    serde_json::from_str(&r.stdout).expect("json")
}

/// JSON to block-style YAML through PyYAML (for mutated Compose copies).
pub fn json_to_yaml(v: &Value) -> String {
    let t = Tmp::new("dump");
    let f = t.path().join("in.json");
    fs::write(&f, serde_json::to_string(v).unwrap()).unwrap();
    let mut c = Command::new("python3");
    c.args([
        "-I",
        "-B",
        "-c",
        "import sys,json,yaml\nprint(yaml.safe_dump(json.load(open(sys.argv[1])),default_flow_style=False,sort_keys=False))",
    ])
    .arg(&f);
    let r = run_cmd(c, 60);
    assert!(r.ok(), "yaml dump\n{}", r.show());
    r.stdout
}

/// The PC-only Compose file of the working tree, as JSON.
pub fn compose() -> Value {
    yaml_to_json(&read_repo(COMPOSE))
}

/// The PC-only Compose file at `base()`, as JSON.
pub fn compose_base() -> Value {
    yaml_to_json(&at_base(COMPOSE))
}

pub fn services(c: &Value) -> BTreeMap<String, Value> {
    c.get("services")
        .and_then(|s| s.as_object())
        .map(|m| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}

pub fn svc(c: &Value, name: &str) -> Value {
    c.get("services")
        .and_then(|s| s.get(name))
        .cloned()
        .unwrap_or_else(|| panic!("{COMPOSE} must define service {name}"))
}

/// A string or a list of scalars as a list of strings.
pub fn str_list(v: Option<&Value>) -> Vec<String> {
    match v {
        None | Some(Value::Null) => vec![],
        Some(Value::String(s)) => s.split_whitespace().map(str::to_string).collect(),
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| match x {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .collect(),
        Some(other) => vec![other.to_string()],
    }
}

/// The healthcheck `test` as a list; a plain string becomes `CMD-SHELL s`.
pub fn hc_test(s: &Value) -> Vec<String> {
    match s.get("healthcheck").and_then(|h| h.get("test")) {
        Some(Value::String(t)) => vec!["CMD-SHELL".into(), t.clone()],
        other => str_list(other),
    }
}

pub fn hc_disabled(s: &Value) -> bool {
    let h = match s.get("healthcheck") {
        Some(h) => h,
        None => return true,
    };
    if h.get("disable").and_then(|d| d.as_bool()) == Some(true) {
        return true;
    }
    let t = hc_test(s);
    t.is_empty() || t[0] == "NONE"
}

/// One mount of a service: (source, target, read_only, type).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub source: String,
    pub target: String,
    pub ro: bool,
    pub kind: String,
}

pub fn mounts(s: &Value) -> Vec<Mount> {
    let mut out = Vec::new();
    for m in s
        .get("volumes")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
    {
        match m {
            Value::String(t) => {
                let parts: Vec<&str> = t.split(':').collect();
                let (src, dst, opts) = match parts.len() {
                    1 => ("", parts[0], ""),
                    2 => (parts[0], parts[1], ""),
                    _ => (parts[0], parts[1], parts[2]),
                };
                let kind = if src.starts_with('.') || src.starts_with('/') {
                    "bind"
                } else if src.is_empty() {
                    "anon"
                } else {
                    "volume"
                };
                out.push(Mount {
                    source: src.into(),
                    target: dst.into(),
                    ro: opts.split(',').any(|o| o == "ro"),
                    kind: kind.into(),
                });
            }
            Value::Object(o) => {
                let g = |k: &str| o.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
                out.push(Mount {
                    source: g("source"),
                    target: g("target"),
                    ro: o.get("read_only").and_then(|v| v.as_bool()).unwrap_or(false),
                    kind: if g("type").is_empty() { "volume".into() } else { g("type") },
                });
            }
            _ => {}
        }
    }
    out
}

/// Names of the Compose `secrets:` of a service (short or long syntax).
pub fn secret_names(s: &Value) -> BTreeSet<String> {
    s.get("secrets")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|x| match x {
            Value::String(n) => Some(n.clone()),
            Value::Object(o) => o.get("source").and_then(|v| v.as_str()).map(str::to_string),
            _ => None,
        })
        .collect()
}

/// `depends_on` as name -> condition (`service_started` for the list form).
pub fn depends(s: &Value) -> BTreeMap<String, String> {
    match s.get("depends_on") {
        Some(Value::Array(a)) => a
            .iter()
            .filter_map(|x| x.as_str())
            .map(|n| (n.to_string(), "service_started".to_string()))
            .collect(),
        Some(Value::Object(o)) => o
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    v.get("condition")
                        .and_then(|c| c.as_str())
                        .unwrap_or("service_started")
                        .to_string(),
                )
            })
            .collect(),
        _ => BTreeMap::new(),
    }
}

/// The inline `configs.pg_hba_conf.content` of a Compose JSON.
pub fn hba_content(c: &Value) -> String {
    c.get("configs")
        .and_then(|x| x.get("pg_hba_conf"))
        .and_then(|x| x.get("content"))
        .and_then(|x| x.as_str())
        .unwrap_or_else(|| panic!("{COMPOSE} must keep configs.pg_hba_conf as inline content"))
        .to_string()
}

/// pg_hba rules: comments cut, whitespace folded, blanks dropped.
pub fn hba_rules(content: &str) -> Vec<String> {
    content
        .lines()
        .map(|l| flat(l.split('#').next().unwrap_or("")))
        .filter(|l| !l.is_empty())
        .collect()
}

/// `sha256sum` of a host file (hex only).
pub fn sha256_file(p: &Path) -> String {
    let mut c = Command::new("sha256sum");
    c.arg(p);
    let r = run_cmd(c, 60);
    assert!(r.ok(), "sha256sum {}: {}", p.display(), r.show());
    r.stdout.split_whitespace().next().unwrap_or("").to_string()
}

/// The image lines of `ops/pc-deploy/pin/images.lock` as service -> image.
pub fn lock_lines(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.split_whitespace();
            (
                it.next().unwrap_or("").to_string(),
                it.next().unwrap_or("").to_string(),
            )
        })
        .collect()
}

/// Files changed by the CR-214 branch's own commits (first parent, no
/// merges, `HIST_BASE..HIST_END`). Merged-in main commits are not counted.
pub fn changed_paths() -> BTreeSet<String> {
    let b = base();
    require_commit(HIST_END);
    let mut set = BTreeSet::new();
    let range = format!("{b}..{HIST_END}");
    for l in git(&["log", "--first-parent", "--no-merges", "--format=", "--name-only", &range]).lines() {
        if !l.trim().is_empty() {
            set.insert(l.trim().to_string());
        }
    }
    set
}

/// Copies tracked working-tree files under `dirs` into `dst` (same layout).
pub fn mirror(dst: &Path, dirs: &[&str]) {
    let root = repo_root();
    let mut args = vec!["ls-files", "-z", "--"];
    args.extend_from_slice(dirs);
    let out = git(&args);
    for rel in out.split('\0').filter(|s| !s.is_empty()) {
        let src = root.join(rel);
        if !src.is_file() {
            continue;
        }
        let to = dst.join(rel);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(&src, &to).unwrap();
    }
    // Untracked, not ignored files in those dirs (a builder's new files
    // before they are committed).
    let mut a2 = vec!["ls-files", "-z", "--others", "--exclude-standard", "--"];
    a2.extend_from_slice(dirs);
    for rel in git(&a2).split('\0').filter(|s| !s.is_empty()) {
        let src = root.join(rel);
        if !src.is_file() {
            continue;
        }
        let to = dst.join(rel);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(&src, &to).unwrap();
    }
}

/// `stat -c <fmt> <path>`.
pub fn stat(fmt: &str, p: &Path) -> String {
    let mut c = Command::new("stat");
    c.args(["-c", fmt]).arg(p);
    let r = run_cmd(c, 30);
    assert!(r.ok(), "stat {}: {}", p.display(), r.show());
    r.stdout.trim().to_string()
}

pub fn my_uid() -> String {
    let mut c = Command::new("id");
    c.arg("-u");
    run_cmd(c, 10).stdout.trim().to_string()
}

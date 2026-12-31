//! Shared helpers for the CR-206e holdout: repo paths, comment-free lines,
//! markdown sections, temp dirs, git and process runs with a timeout.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods, // test harness timeouts and unique names use the wall clock
    dead_code
)]

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

pub const SCRIPT: &str = "ops/pc-deploy/switch-back.sh";
pub const STOP: &str = "ops/pc-deploy/stop.sh";
pub const SELF_TEST: &str = "ops/pc-deploy/test-switch-back.sh";
pub const ROLLBACK: &str = "packaging/ROLLBACK.md";
pub const CHECKLIST: &str = "packaging/CHECKLIST.md";
pub const EVIDENCE: &str = "evidence/CR-206e";

/// The seven self-test cases of spec req 9 / AC 4.
pub const CASES: &[&str] = &[
    "bad_input_refused",
    "switch_back_keeps_volume",
    "second_run_noop",
    "copy_failure_leaves_original",
    "no_volume_removal",
    "others_untouched",
    "teardown_clean",
];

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

/// The leading comment block of a shell script: every line after an
/// optional shebang up to the first line that is not a `#` comment.
pub fn header_block(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if i == 0 && line.starts_with("#!") {
            continue;
        }
        if line.trim_start().starts_with('#') {
            out.push(line.trim_end().to_string());
        } else {
            break;
        }
    }
    out
}

/// The line with a shell comment removed: a whole-line comment becomes
/// empty, and a ` #...` tail (a `#` after whitespace, outside quotes) is cut.
pub fn strip_comment(line: &str) -> String {
    let t = line.trim_start();
    if t.starts_with('#') {
        return String::new();
    }
    let mut sq = false;
    let mut dq = false;
    let mut prev_ws = true;
    for (i, c) in line.char_indices() {
        match c {
            '\'' if !dq => sq = !sq,
            '"' if !sq => dq = !dq,
            '#' if !sq && !dq && prev_ws => return line[..i].trim_end().to_string(),
            _ => {}
        }
        prev_ws = c.is_whitespace();
    }
    line.trim_end().to_string()
}

/// Non-comment, non-blank lines with their 1-based numbers.
pub fn code_lines(text: &str) -> Vec<(usize, String)> {
    text.lines()
        .enumerate()
        .map(|(i, l)| (i + 1, strip_comment(l)))
        .filter(|(_, l)| !l.trim().is_empty())
        .collect()
}

/// The body of a markdown section: from the heading line whose text
/// contains `needle` (any level) up to the next heading of the same or a
/// higher level. `None` when no heading matches.
pub fn section(md: &str, needle: &str) -> Option<String> {
    let lines: Vec<&str> = md.lines().collect();
    let level = |l: &str| -> Option<usize> {
        let n = l.chars().take_while(|c| *c == '#').count();
        (n > 0 && l[n..].starts_with(' ')).then_some(n)
    };
    let start = lines
        .iter()
        .position(|l| level(l).is_some() && l.contains(needle))?;
    let lv = level(lines[start]).unwrap();
    let mut body = Vec::new();
    for l in &lines[start + 1..] {
        if level(l).is_some_and(|n| n <= lv) {
            break;
        }
        body.push(*l);
    }
    Some(body.join("\n"))
}

/// Whitespace runs folded to one space, for phrase checks across wraps.
pub fn flat(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A temp dir removed on drop. Unique per process and call.
pub struct Tmp(pub PathBuf);

impl Tmp {
    pub fn new(tag: &str) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!("hc206e-{tag}-{}-{n}", std::process::id()));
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

/// A unique small number for names in this process.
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
    format!("{:x}{:x}{:x}", t, std::process::id(), uniq())
}

/// `git -C <repo> <args>`; stdout as text. Panics on failure.
pub fn git(args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo_root())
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

/// The commit the branch is measured against: the merge base with
/// `origin/main` (falls back to `origin/main` itself).
pub fn base() -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo_root())
        .args(["merge-base", "HEAD", "origin/main"])
        .output()
        .expect("git");
    if out.status.success() {
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    } else {
        "origin/main".to_string()
    }
}

/// The fixed historical CR-206e change (CR-213): PR #1003's merge
/// `91dda5e6` has first parent `HIST_BASE` (main before CR-206e) and second
/// parent `HIST_END` (the CR-206e branch tip). s06 measures the diff scope
/// between these two, so it gives the same answer on every branch.
pub const HIST_BASE: &str = "5e18eae84667ae9f68463e3e0aa5f30379d01def";
pub const HIST_END: &str = "dcf83fbce12482c9a2bce70bb7a0e42d474b100b";

/// Panics with a clear message unless `sha` is a commit in this clone
/// (a shallow or partial clone may lack the historical CR-206e commits).
pub fn require_commit(sha: &str) {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo_root())
        .args(["cat-file", "-e", &format!("{sha}^{{commit}}")])
        .output()
        .expect("git must be on PATH");
    assert!(
        out.status.success(),
        "historical CR-206e commit {sha} is missing from this clone (shallow clone?); \
         fetch full history (e.g. `git fetch --unshallow origin`) and rerun. \
         This test does not skip. git said: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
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
        let mut s = String::new();
        let _ = so.read_to_string(&mut s);
        s
    });
    let te = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = se.read_to_string(&mut s);
        s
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

//! Shared helpers for the CR-111 holdout: repo paths, temp dirs, staging
//! the three files, running the check and matching its violation lines.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

pub const COMPOSE: &str = "deploy/compose.yaml";
pub const PG_CONF: &str = "deploy/pg/postgresql.conf";
pub const PG_HBA: &str = "deploy/pg/pg_hba.conf";
pub const CHECK: &str = "deploy/pg/bind-check.sh";
pub const CHECK_TEST: &str = "deploy/pg/test.sh";
pub const FIXTURES: &str = "deploy/pg/test-fixtures";

pub const CMD_REASON_PREFIX: &str = "command overrides listen_addresses in service ";

pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

/// Reads a repo file as text with CRLF folded to LF.
pub fn read_repo(rel: &str) -> String {
    let path = repo_root().join(rel);
    let raw = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{rel} must exist and be UTF-8 text: {e}"));
    raw.replace("\r\n", "\n")
}

/// Leading-space count of a line.
pub fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// A temp dir removed on drop. Unique per process and call.
pub struct Tmp(pub PathBuf);

impl Tmp {
    pub fn new(tag: &str) -> Self {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::SeqCst);
        let p = std::env::temp_dir().join(format!("cr111-{tag}-{}-{n}", std::process::id()));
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

/// The three files' text, LF line ends.
#[derive(Clone)]
pub struct Trio {
    pub compose: String,
    pub conf: String,
    pub hba: String,
}

impl Trio {
    pub fn real() -> Self {
        Trio {
            compose: read_repo(COMPOSE),
            conf: read_repo(PG_CONF),
            hba: read_repo(PG_HBA),
        }
    }

    pub fn with_compose(&self, compose: String) -> Self {
        Trio {
            compose,
            ..self.clone()
        }
    }

    pub fn with_conf(&self, conf: String) -> Self {
        Trio {
            conf,
            ..self.clone()
        }
    }

    pub fn crlf(&self) -> Self {
        Trio {
            compose: self.compose.replace('\n', "\r\n"),
            conf: self.conf.replace('\n', "\r\n"),
            hba: self.hba.replace('\n', "\r\n"),
        }
    }
}

#[derive(Debug)]
pub struct Run {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Run {
    pub fn describe(&self) -> String {
        format!(
            "exit={:?}\n--stdout--\n{}\n--stderr--\n{}",
            self.code, self.stdout, self.stderr
        )
    }

    /// Non-blank stderr lines.
    pub fn err_lines(&self) -> Vec<&str> {
        self.stderr.lines().filter(|l| !l.trim().is_empty()).collect()
    }
}

pub fn tree(dir: &Path) -> BTreeSet<PathBuf> {
    let mut out = BTreeSet::new();
    let Ok(entries) = fs::read_dir(dir) else {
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

/// Runs `bash <repo>/deploy/pg/bind-check.sh <args>` from a fresh empty dir
/// with a fresh empty `TMPDIR` and only `PATH` kept; fails if either dir
/// gains an entry.
pub fn run_check(args: &[OsString]) -> Run {
    let work = Tmp::new("run");
    let cwd = work.path().join("cwd");
    let tmpd = work.path().join("tmp");
    fs::create_dir_all(&cwd).unwrap();
    fs::create_dir_all(&tmpd).unwrap();
    let mut cmd = Command::new("bash");
    cmd.arg(repo_root().join(CHECK))
        .args(args)
        .current_dir(&cwd)
        .env_clear();
    if let Some(path) = std::env::var_os("PATH") {
        cmd.env("PATH", path);
    }
    cmd.env("TMPDIR", &tmpd);
    let out = cmd.output().expect("bash must be on PATH");
    assert!(tree(&cwd).is_empty(), "bind-check.sh wrote into its cwd: {:?}", tree(&cwd));
    assert!(tree(&tmpd).is_empty(), "bind-check.sh wrote into TMPDIR: {:?}", tree(&tmpd));
    Run {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

/// Stages the trio as `compose.yaml`, `postgresql.conf`, `pg_hba.conf` in a
/// fresh temp dir and runs the check.
pub fn check_trio(trio: &Trio) -> Run {
    let base = Tmp::new("trio");
    let dir = base.path().join("in");
    fs::create_dir_all(&dir).unwrap();
    let c = dir.join("compose.yaml");
    let p = dir.join("postgresql.conf");
    let h = dir.join("pg_hba.conf");
    fs::write(&c, &trio.compose).unwrap();
    fs::write(&p, &trio.conf).unwrap();
    fs::write(&h, &trio.hba).unwrap();
    run_check(&[c.into(), p.into(), h.into()])
}

/// 1-based number of the single line containing `needle`. Panics when the
/// count is not exactly one (the test input is malformed).
pub fn line_of(src: &str, needle: &str) -> usize {
    let hits: Vec<usize> = src
        .split('\n')
        .enumerate()
        .filter(|(_, l)| l.contains(needle))
        .map(|(i, _)| i + 1)
        .collect();
    assert_eq!(hits.len(), 1, "test input must hold {needle:?} on exactly one line, got {hits:?}");
    hits[0]
}

/// Appends a line to a file's text.
pub fn append(src: &str, line: &str) -> String {
    let mut s = src.to_owned();
    if !s.ends_with('\n') {
        s.push('\n');
    }
    s.push_str(line);
    s.push('\n');
    s
}

/// Replaces the `command:` line of `service` in the compose text with
/// `f(key_indent, old_line)` (which may span several lines).
pub fn replace_command(compose: &str, service: &str, f: impl Fn(&str, &str) -> String) -> String {
    let lines: Vec<&str> = compose.split('\n').collect();
    let header = format!("{service}:");
    let start = lines
        .iter()
        .position(|l| indent(l) == 2 && l.trim() == header)
        .unwrap_or_else(|| panic!("compose.yaml has no service {service}"));
    let mut hit = None;
    for (i, l) in lines.iter().enumerate().skip(start + 1) {
        if !l.trim().is_empty() && indent(l) <= 2 {
            break;
        }
        if indent(l) == 4 && l.trim_start().starts_with("command:") {
            hit = Some(i);
            break;
        }
    }
    let i = hit.unwrap_or_else(|| panic!("service {service} has no command: line"));
    let ind = &lines[i][..indent(lines[i])];
    let mut out: Vec<String> = lines.iter().map(|s| (*s).to_owned()).collect();
    out[i] = f(ind, lines[i]);
    out.join("\n")
}

/// True when the run is exit 1 with exactly the `want` violation lines (each
/// given as the `<file name>:<line>: <reason>` tail; the check may print the
/// file as the full path it was given).
pub fn exactly(run: &Run, want: &[String]) -> Result<(), String> {
    if run.code != Some(1) {
        return Err(format!("want exit 1\n{}", run.describe()));
    }
    let got = run.err_lines();
    if got.len() != want.len() {
        return Err(format!(
            "want exactly {} stderr line(s): {want:?}\n{}",
            want.len(),
            run.describe()
        ));
    }
    for w in want {
        let n = got.iter().filter(|l| l.trim_end().ends_with(w.as_str())).count();
        if n != 1 {
            return Err(format!("want one stderr line ending {w:?}\n{}", run.describe()));
        }
    }
    Ok(())
}

/// Exit 0 with empty stderr.
pub fn clean(run: &Run) -> Result<(), String> {
    if run.code == Some(0) && run.stderr.is_empty() {
        Ok(())
    } else {
        Err(format!("want exit 0, empty stderr\n{}", run.describe()))
    }
}

/// Asserts no case failed, listing every miss.
pub fn all_ok(misses: Vec<String>) {
    assert!(
        misses.is_empty(),
        "{} case(s) failed:\n\n{}",
        misses.len(),
        misses.join("\n\n")
    );
}

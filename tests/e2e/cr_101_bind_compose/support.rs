//! Shared helpers for the CR-101 holdout: repo paths, comment-free lines,
//! temp dirs, staging the three files and running the check.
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

pub const SUBNET: &str = "172.31.101.0/24";
pub const PG_ADDR: &str = "172.31.101.10";

pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

/// Reads a repo file as text with every `\r` before `\n` dropped, so a
/// Windows checkout reads the same as a Linux one.
pub fn read_repo(rel: &str) -> String {
    let path = repo_root().join(rel);
    let raw = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{rel} must exist and be UTF-8 text: {e}"));
    raw.replace("\r\n", "\n")
}

/// The line with any `#` comment removed and trimmed. Empty for a comment
/// or blank line.
pub fn strip_comment(line: &str) -> &str {
    match line.find('#') {
        Some(i) => line[..i].trim(),
        None => line.trim(),
    }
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
        let p = std::env::temp_dir().join(format!(
            "toolaah-cr101-{tag}-{}-{n}",
            std::process::id()
        ));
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

/// The three real files, LF line ends.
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

    pub fn crlf(&self) -> Self {
        Trio {
            compose: self.compose.replace('\n', "\r\n"),
            conf: self.conf.replace('\n', "\r\n"),
            hba: self.hba.replace('\n', "\r\n"),
        }
    }
}

/// Which of the three files a case touches; the check's stderr must name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Compose,
    Conf,
    Hba,
}

impl Which {
    pub fn file_name(self) -> &'static str {
        match self {
            Which::Compose => "compose.yaml",
            Which::Conf => "postgresql.conf",
            Which::Hba => "pg_hba.conf",
        }
    }
}

/// Output of one check run.
#[derive(Debug)]
pub struct Run {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Every path under `dir`, recursive.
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

/// Writes the trio to `<base>/in/` and returns the three paths in argument
/// order (compose, postgresql.conf, pg_hba.conf).
pub fn stage(base: &Path, trio: &Trio) -> [PathBuf; 3] {
    let dir = base.join("in");
    fs::create_dir_all(&dir).unwrap();
    let c = dir.join("compose.yaml");
    let p = dir.join("postgresql.conf");
    let h = dir.join("pg_hba.conf");
    fs::write(&c, &trio.compose).unwrap();
    fs::write(&p, &trio.conf).unwrap();
    fs::write(&h, &trio.hba).unwrap();
    [c, p, h]
}

/// Runs `bash <repo>/deploy/pg/bind-check.sh <args>` from a fresh empty
/// working dir with a fresh empty `TMPDIR`, and fails if either gains an
/// entry (the check writes no file). `env` is applied after `env_clear`
/// with only `PATH` kept.
pub fn run_check_env(args: &[OsString], env: &[(&str, &str)]) -> Run {
    let work = Tmp::new("run");
    let cwd = work.path().join("cwd");
    let tmpd = work.path().join("tmp");
    fs::create_dir_all(&cwd).unwrap();
    fs::create_dir_all(&tmpd).unwrap();
    let script = repo_root().join(CHECK);
    let mut cmd = Command::new("bash");
    cmd.arg(&script).args(args).current_dir(&cwd).env_clear();
    if let Some(path) = std::env::var_os("PATH") {
        cmd.env("PATH", path);
    }
    cmd.env("TMPDIR", &tmpd);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd.output().expect("bash must be on PATH");
    assert!(
        tree(&cwd).is_empty(),
        "bind-check.sh wrote into its working directory: {:?}",
        tree(&cwd)
    );
    assert!(
        tree(&tmpd).is_empty(),
        "bind-check.sh wrote into TMPDIR: {:?}",
        tree(&tmpd)
    );
    Run {
        code: out.status.code(),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

pub fn run_check(args: &[OsString]) -> Run {
    run_check_env(args, &[])
}

/// Stages `trio` under a fresh temp dir and runs the check on it.
pub fn check_trio(trio: &Trio) -> Run {
    let base = Tmp::new("trio");
    let [c, p, h] = stage(base.path(), trio);
    run_check(&[c.into(), p.into(), h.into()])
}

/// Replaces every line containing `needle` with `f(indent_str, line)`.
/// Panics if no line contains it (the real file does not match the spec).
pub fn replace_line(src: &str, needle: &str, f: impl Fn(&str, &str) -> String) -> String {
    let mut hit = false;
    let mut out = String::with_capacity(src.len() + 64);
    for line in src.split_inclusive('\n') {
        let body = line.strip_suffix('\n').unwrap_or(line);
        if body.contains(needle) {
            hit = true;
            let ind = &body[..indent(body)];
            out.push_str(&f(ind, body));
            out.push('\n');
        } else {
            out.push_str(line);
        }
    }
    assert!(hit, "real file has no line containing {needle:?}");
    out
}

/// Drops every line containing `needle`. Panics if none does.
pub fn drop_line(src: &str, needle: &str) -> String {
    let n = src.lines().filter(|l| l.contains(needle)).count();
    assert!(n > 0, "real file has no line containing {needle:?}");
    src.split_inclusive('\n')
        .filter(|l| !l.contains(needle))
        .collect()
}

/// Replaces the substring everywhere. Panics if absent.
pub fn sub(src: &str, from: &str, to: &str) -> String {
    assert!(src.contains(from), "real file has no {from:?}");
    src.replace(from, to)
}

/// Appends a line (with a newline before it if the file lacks one).
pub fn append(src: &str, line: &str) -> String {
    let mut s = src.to_owned();
    if !s.ends_with('\n') {
        s.push('\n');
    }
    s.push_str(line);
    s.push('\n');
    s
}

/// Replaces the active `listen_addresses` line.
pub fn set_listen(conf: &str, new_line: &str) -> String {
    let mut hit = false;
    let out: String = conf
        .split_inclusive('\n')
        .map(|l| {
            if l.trim_start().starts_with("listen_addresses") {
                hit = true;
                format!("{new_line}\n")
            } else {
                l.to_owned()
            }
        })
        .collect();
    assert!(hit, "postgresql.conf has no active listen_addresses line");
    out
}

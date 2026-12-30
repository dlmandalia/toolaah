//! CLI checks without Docker: the script is copied into a scratch tree with
//! a recording fake `stop.sh`, and run with a recording fake `docker` first
//! on PATH (or no `docker` at all). Unix only.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::support::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const MUTATING: &[&str] = &[
    "run", "create", "stop", "start", "restart", "kill", "rm", "up", "down", "prune", "pull",
    "pause", "exec", "cp",
];

struct Tree {
    tmp: Tmp,
}

impl Tree {
    fn new(tag: &str, with_stop: bool) -> Self {
        let tmp = Tmp::new(tag);
        let root = tmp.path();
        let pc = root.join("ops/pc-deploy");
        fs::create_dir_all(&pc).unwrap();
        fs::copy(repo_root().join(SCRIPT), pc.join("switch-back.sh"))
            .unwrap_or_else(|e| panic!("{SCRIPT} must exist: {e}"));
        if with_stop {
            write_exec(
                &pc.join("stop.sh"),
                &format!(
                    "#!/usr/bin/env bash\necho \"$@\" >> '{}'\necho 'stop: stopped; volumes kept'\nexit 0\n",
                    root.join("stop.calls").display()
                ),
            );
        }
        fs::create_dir_all(root.join("deploy")).unwrap();
        fs::write(
            root.join("deploy/compose.pc-only.yaml"),
            "name: hc206e-none\nservices:\n  toolaah-postgres:\n    image: postgres:16\n",
        )
        .unwrap();
        let bin = root.join("fakebin");
        fs::create_dir_all(&bin).unwrap();
        write_exec(
            &bin.join("docker"),
            &format!(
                "#!/usr/bin/env bash\n{{ printf '%s\\037' \"$@\"; printf '\\036'; }} >> '{}'\nexit 0\n",
                root.join("docker.calls").display()
            ),
        );
        Tree { tmp }
    }

    fn root(&self) -> &Path {
        self.tmp.path()
    }

    fn state(&self) -> PathBuf {
        self.root().join("state")
    }

    fn compose(&self) -> PathBuf {
        self.root().join("deploy/compose.pc-only.yaml")
    }

    /// Runs the copied script from the tree root with `path` as PATH.
    fn run(&self, args: &[&str], path: &str) -> Run {
        let mut cmd = Command::new("bash");
        cmd.arg(self.root().join("ops/pc-deploy/switch-back.sh"))
            .args(args)
            .current_dir(self.root())
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.root());
        run_cmd(cmd, 60)
    }

    fn fake_path(&self) -> String {
        format!(
            "{}:/usr/local/bin:/usr/bin:/bin",
            self.root().join("fakebin").display()
        )
    }

    /// A PATH holding links to every tool on the usual PATH except docker.
    fn no_docker_path(&self) -> String {
        let d = self.root().join("nodocker");
        fs::create_dir_all(&d).unwrap();
        for dir in ["/usr/local/bin", "/usr/bin", "/bin"] {
            let Ok(rd) = fs::read_dir(dir) else { continue };
            for e in rd.flatten() {
                let name = e.file_name();
                let n = name.to_string_lossy();
                if n.starts_with("docker") {
                    continue;
                }
                let link = d.join(&name);
                if !link.exists() {
                    let _ = std::os::unix::fs::symlink(e.path(), &link);
                }
            }
        }
        d.display().to_string()
    }

    fn docker_calls(&self) -> Vec<Vec<String>> {
        let raw = fs::read_to_string(self.root().join("docker.calls")).unwrap_or_default();
        raw.split('\u{1e}')
            .filter(|r| !r.is_empty())
            .map(|r| {
                r.split('\u{1f}')
                    .filter(|a| !a.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .collect()
    }

    fn stop_called(&self) -> bool {
        self.root().join("stop.calls").exists()
    }

    fn assert_nothing_done(&self, what: &str, r: &Run) {
        let muts: Vec<Vec<String>> = self
            .docker_calls()
            .into_iter()
            .filter(|c| c.iter().any(|a| MUTATING.contains(&a.as_str())))
            .collect();
        assert!(
            muts.is_empty(),
            "{what}: mutating docker calls {muts:?}\n{}",
            r.show()
        );
        assert!(
            !self.stop_called(),
            "{what}: stop.sh must not be called\n{}",
            r.show()
        );
        assert!(
            !self.state().exists(),
            "{what}: the state dir must not be created\n{}",
            r.show()
        );
    }
}

fn write_exec(p: &Path, body: &str) {
    fs::write(p, body).unwrap();
    fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
}

fn base_args(t: &Tree) -> Vec<String> {
    vec![
        "--project".into(),
        "hc206e-none".into(),
        "--compose-file".into(),
        t.compose().display().to_string(),
        "--state-dir".into(),
        t.state().display().to_string(),
    ]
}

fn one_err_line(what: &str, r: &Run) {
    let lines: Vec<&str> = r.stderr.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(
        lines.len(),
        1,
        "{what}: exactly one stderr line\n{}",
        r.show()
    );
    assert!(
        lines[0].starts_with("switch-back: "),
        "{what}: the error line must start with `switch-back: `\n{}",
        r.show()
    );
}

/// c01 (req 1, req 2, AC 1): unknown options, an option without its value
/// and every invalid `--archive` give `usage:` and exit 2 before any docker
/// call, any stop.sh call or any state write.
#[test]
fn c01_usage_refusals_exit_2_touch_nothing() {
    let cases: Vec<(&str, Vec<String>)> = vec![
        ("--bogus", vec!["--bogus".into()]),
        ("positional", vec!["extra".into()]),
        ("--archive without value", vec!["--archive".into()]),
        ("--project without value", vec!["--project".into()]),
        ("--state-dir without value", vec!["--state-dir".into()]),
        (
            "--compose-file without value",
            vec!["--compose-file".into()],
        ),
        ("--confirm (not an option here)", vec!["--confirm".into()]),
    ];
    for (what, extra) in cases {
        let t = Tree::new("c01", true);
        let mut args = base_args(&t);
        args.extend(extra);
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        let r = t.run(&a, &t.fake_path());
        assert_eq!(r.code, Some(2), "{what}: exit 2\n{}", r.show());
        assert!(
            r.stderr.contains("usage:"),
            "{what}: `usage:` on stderr\n{}",
            r.show()
        );
        t.assert_nothing_done(what, &r);
    }
    for bad in [
        "", "bad name", "-lead", "_lead", ".lead", "a/b", "a:b", "x;y", "é",
    ] {
        let t = Tree::new("c01a", true);
        let mut args = base_args(&t);
        args.push("--archive".into());
        args.push(bad.into());
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        let r = t.run(&a, &t.fake_path());
        let what = format!("--archive {bad:?}");
        assert_eq!(r.code, Some(2), "{what}: exit 2\n{}", r.show());
        assert!(
            r.stderr.contains("usage:"),
            "{what}: `usage:` on stderr\n{}",
            r.show()
        );
        t.assert_nothing_done(&what, &r);
    }
    // Bare `--bogus` with the defaults (AC 1 verbatim, on the real path).
    let t = Tree::new("c01b", true);
    let r = t.run(&["--bogus"], &t.fake_path());
    assert_eq!(r.code, Some(2), "AC 1: --bogus exits 2\n{}", r.show());
    assert!(
        r.stderr.contains("usage:"),
        "AC 1: usage: on stderr\n{}",
        r.show()
    );
    assert!(
        r.stdout.trim().is_empty(),
        "AC 1: the usage goes to stderr\n{}",
        r.show()
    );
}

/// c02 (req 2): a missing Compose file or stop.sh exits 2 naming it; no
/// docker exits 1; a project with no containers exits 4. Each is one
/// `switch-back: ` stderr line and changes nothing.
#[test]
fn c02_input_and_state_refusals() {
    // Missing compose file.
    let t = Tree::new("c02a", true);
    let mut args = base_args(&t);
    let missing = t.root().join("no/such/compose.yaml").display().to_string();
    args[3] = missing.clone();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let r = t.run(&a, &t.fake_path());
    assert_eq!(
        r.code,
        Some(2),
        "missing compose file: exit 2\n{}",
        r.show()
    );
    assert!(
        r.stderr.contains(&missing) || r.stderr.contains("compose.yaml"),
        "must name the file\n{}",
        r.show()
    );
    one_err_line("missing compose file", &r);
    t.assert_nothing_done("missing compose file", &r);

    // Missing stop.sh.
    let t = Tree::new("c02b", false);
    let args = base_args(&t);
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let r = t.run(&a, &t.fake_path());
    assert_eq!(r.code, Some(2), "missing stop.sh: exit 2\n{}", r.show());
    assert!(
        r.stderr.contains("stop.sh"),
        "must name stop.sh\n{}",
        r.show()
    );
    one_err_line("missing stop.sh", &r);
    t.assert_nothing_done("missing stop.sh", &r);

    // No docker on PATH.
    let t = Tree::new("c02c", true);
    let args = base_args(&t);
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let p = t.no_docker_path();
    let r = t.run(&a, &p);
    assert_eq!(r.code, Some(1), "docker not on PATH: exit 1\n{}", r.show());
    one_err_line("docker not on PATH", &r);
    assert!(
        r.stderr.contains("docker"),
        "must name docker\n{}",
        r.show()
    );
    t.assert_nothing_done("docker not on PATH", &r);

    // A project with no container (the fake docker lists nothing).
    let t = Tree::new("c02d", true);
    let args = base_args(&t);
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let r = t.run(&a, &t.fake_path());
    assert_eq!(r.code, Some(4), "missing project: exit 4\n{}", r.show());
    one_err_line("missing project", &r);
    t.assert_nothing_done("missing project", &r);
}

//! A throwaway stand-in of the PC-only stack for the real-Docker cases.
//!
//! Project `hc206e-<case>-<pid>-<n>` (P) runs digest-pinned `postgres:16`
//! as `toolaah-postgres` on volume `pgdata`, and busybox as `toolaah-core`
//! and `toolaah-wa-bridge` (`waqueue`). No host port. Its pin is recorded as
//! `<state>/current.pin`, as `start.sh` would, so the real `stop.sh` runs.
//!
//! Decoys outside P, all sharing the P prefix so a name-prefix match would
//! catch them: a "sheet" container `P-sheet` (no Compose label), a
//! neighbour project `P-nb` with its own `pgdata` volume, and a plain
//! volume `P_pgdata_old`.
//!
//! Every docker call of the script under test goes through a recording
//! wrapper first on PATH; the wrapper can fail the n-th `docker run` that
//! names the archive volume. Teardown removes only what this file made, by
//! exact name or exact label.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods, // readiness deadlines use the wall clock
    dead_code
)]

use super::support::*;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

pub struct Images {
    /// `postgres:16@sha256:<hex>`
    pub pg: String,
    pub pg_hex: String,
    /// `sha256:<hex>` image id.
    pub pg_id: String,
    /// `busybox:1@sha256:<hex>`
    pub bb: String,
    pub docker: String,
}

pub fn docker(args: &[&str]) -> Run {
    let mut c = Command::new(&images().docker);
    c.args(args);
    run_cmd(c, 300)
}

pub fn docker_ok(args: &[&str]) -> String {
    let r = docker(args);
    assert_eq!(r.code, Some(0), "docker {args:?} failed\n{}", r.show());
    r.stdout
}

fn real_docker() -> String {
    let out = Command::new("bash")
        .args(["-c", "command -v docker"])
        .output()
        .expect("bash");
    let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(
        out.status.success() && !p.is_empty(),
        "these cases need Docker on PATH (they fail, never skip)"
    );
    p
}

fn pinned(docker: &str, tag: &str) -> (String, String) {
    let inspect = |d: &str| {
        Command::new(d)
            .args([
                "image",
                "inspect",
                "-f",
                "{{range .RepoDigests}}{{println .}}{{end}}",
                tag,
            ])
            .output()
            .unwrap()
    };
    let mut out = inspect(docker);
    if !out.status.success() {
        let p = Command::new(docker)
            .args(["pull", "-q", tag])
            .output()
            .unwrap();
        assert!(p.status.success(), "docker pull {tag} failed");
        out = inspect(docker);
    }
    let s = String::from_utf8_lossy(&out.stdout).into_owned();
    let repo = tag.split(':').next().unwrap();
    let hex = s
        .lines()
        .find_map(|l| {
            let (name, hex) = l.split_once("@sha256:")?;
            (name == repo || name.ends_with(&format!("/{repo}"))).then(|| hex.trim().to_string())
        })
        .unwrap_or_else(|| panic!("no repo digest for {tag}: {s}"));
    (format!("{tag}@sha256:{hex}"), hex)
}

pub fn images() -> &'static Images {
    static I: OnceLock<Images> = OnceLock::new();
    I.get_or_init(|| {
        let d = real_docker();
        let v = Command::new(&d)
            .args(["version", "-f", "{{.Server.Version}}"])
            .output()
            .unwrap();
        assert!(v.status.success(), "the Docker daemon must be reachable");
        let (pg, pg_hex) = pinned(&d, "postgres:16");
        let (bb, _) = pinned(&d, "busybox:1");
        let id = Command::new(&d)
            .args(["image", "inspect", "-f", "{{.Id}}", &pg])
            .output()
            .unwrap();
        let pg_id = String::from_utf8_lossy(&id.stdout).trim().to_string();
        Images {
            pg,
            pg_hex,
            pg_id,
            bb,
            docker: d,
        }
    })
}

/// Wrapper behaviour for one script run.
#[derive(Clone, Default)]
pub struct Inject {
    /// Fail the n-th `docker run` whose arguments name this volume.
    pub fail_nth_run_naming: Option<(u32, String)>,
}

pub struct Stack {
    pub project: String,
    pub work: Tmp,
    pub compose: PathBuf,
    pub state: PathBuf,
    pub pin: PathBuf,
    pub sheet: String,
    pub neighbour: String,
    pub nb_compose: PathBuf,
    pub decoy_volume: String,
    pub marker: String,
    pub extra_projects: std::cell::RefCell<Vec<(String, PathBuf)>>,
    pub extra_volumes: std::cell::RefCell<Vec<String>>,
    pub extra_containers: std::cell::RefCell<Vec<String>>,
}

const STANDIN_CMD: &str = r#"["sh", "-c", "trap 'exit 0' TERM INT; while :; do sleep 1; done"]"#;

impl Stack {
    pub fn new(case: &str) -> Stack {
        let im = images();
        let project = format!("hc206e-{case}-{}-{}", std::process::id(), uniq());
        let work = Tmp::new(case);
        let compose = work.path().join("compose.yaml");
        fs::write(
            &compose,
            format!(
                "name: {project}\n\
                 services:\n\
                 \x20 toolaah-postgres:\n\
                 \x20   image: {pg}\n\
                 \x20   environment:\n\
                 \x20     POSTGRES_HOST_AUTH_METHOD: trust\n\
                 \x20   volumes:\n\
                 \x20     - pgdata:/var/lib/postgresql/data\n\
                 \x20 toolaah-core:\n\
                 \x20   image: {bb}\n\
                 \x20   command: {STANDIN_CMD}\n\
                 \x20 toolaah-wa-bridge:\n\
                 \x20   image: {bb}\n\
                 \x20   command: {STANDIN_CMD}\n\
                 \x20   volumes:\n\
                 \x20     - waqueue:/var/lib/toolaah/waqueue\n\
                 volumes:\n\
                 \x20 pgdata: {{}}\n\
                 \x20 waqueue: {{}}\n",
                pg = im.pg,
                bb = im.bb
            ),
        )
        .unwrap();
        let pin = work.path().join("images.lock");
        fs::write(
            &pin,
            format!(
                "# holdout CR-206e stand-in pin\ntoolaah-postgres {}\ntoolaah-core {}\ntoolaah-wa-bridge {}\n",
                im.pg, im.bb, im.bb
            ),
        )
        .unwrap();
        let state = work.path().join("state");
        fs::create_dir_all(&state).unwrap();
        fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
        fs::copy(&pin, state.join("current.pin")).unwrap();

        let neighbour = format!("{project}-nb");
        let nb_compose = work.path().join("neighbour.yaml");
        fs::write(
            &nb_compose,
            format!(
                "name: {neighbour}\n\
                 services:\n\
                 \x20 toolaah-postgres:\n\
                 \x20   image: {bb}\n\
                 \x20   command: {STANDIN_CMD}\n\
                 \x20   volumes:\n\
                 \x20     - pgdata:/data\n\
                 volumes:\n\
                 \x20 pgdata: {{}}\n",
                bb = im.bb
            ),
        )
        .unwrap();
        let sheet = format!("{project}-sheet");
        let decoy_volume = format!("{project}_pgdata_old");

        let s = Stack {
            project,
            work,
            compose,
            state,
            pin,
            sheet,
            neighbour,
            nb_compose,
            decoy_volume,
            marker: format!("m-{}", token()),
            extra_projects: Default::default(),
            extra_volumes: Default::default(),
            extra_containers: Default::default(),
        };
        s.compose_cmd(&s.project, &s.compose, &["up", "-d", "--quiet-pull"]);
        s.compose_cmd(&s.neighbour, &s.nb_compose, &["up", "-d", "--quiet-pull"]);
        docker_ok(&[
            "run",
            "-d",
            "--name",
            &s.sheet,
            "--network",
            "none",
            &im.bb,
            "sh",
            "-c",
            "trap 'exit 0' TERM INT; while :; do sleep 1; done",
        ]);
        docker_ok(&["volume", "create", &s.decoy_volume]);
        s.write_marker();
        s
    }

    pub fn compose_cmd(&self, project: &str, file: &Path, args: &[&str]) -> String {
        let f = file.display().to_string();
        let mut a = vec!["compose", "-p", project, "-f", &f];
        a.extend_from_slice(args);
        docker_ok(&a)
    }

    pub fn pgdata(&self) -> String {
        format!("{}_pgdata", self.project)
    }

    pub fn waqueue(&self) -> String {
        format!("{}_waqueue", self.project)
    }

    fn pg_container(&self) -> String {
        let out = docker_ok(&[
            "ps",
            "-q",
            "--no-trunc",
            "--filter",
            &format!("label=com.docker.compose.project={}", self.project),
            "--filter",
            "label=com.docker.compose.service=toolaah-postgres",
        ]);
        out.lines()
            .next()
            .unwrap_or_else(|| panic!("toolaah-postgres of {} is not running", self.project))
            .to_string()
    }

    fn write_marker(&self) {
        let c = self.pg_container();
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let r = docker(&[
                "exec",
                &c,
                "pg_isready",
                "-h",
                "127.0.0.1",
                "-U",
                "postgres",
            ]);
            if r.code == Some(0) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "stand-in postgres not ready\n{}",
                r.show()
            );
            std::thread::sleep(Duration::from_millis(500));
        }
        let sql = format!(
            "CREATE TABLE holdout_marker(v text); INSERT INTO holdout_marker VALUES ('{}'); CHECKPOINT;",
            self.marker
        );
        docker_ok(&[
            "exec",
            &c,
            "psql",
            "-h",
            "127.0.0.1",
            "-U",
            "postgres",
            "-v",
            "ON_ERROR_STOP=1",
            "-qc",
            &sql,
        ]);
    }

    /// Ids of every container (any state) of project P.
    pub fn project_ids(&self) -> Vec<String> {
        let out = docker_ok(&[
            "ps",
            "-aq",
            "--no-trunc",
            "--filter",
            &format!("label=com.docker.compose.project={}", self.project),
        ]);
        let mut v: Vec<String> = out.lines().map(str::to_string).collect();
        v.sort();
        v
    }

    pub fn ids_of_project(project: &str) -> Vec<String> {
        let out = docker_ok(&[
            "ps",
            "-aq",
            "--no-trunc",
            "--filter",
            &format!("label=com.docker.compose.project={project}"),
        ]);
        let mut v: Vec<String> = out.lines().map(str::to_string).collect();
        v.sort();
        v
    }

    /// `id name status startedAt finishedAt restarts` per container.
    pub fn snap(ids: &[String]) -> Vec<String> {
        if ids.is_empty() {
            return vec![];
        }
        let mut a = vec![
            "inspect",
            "-f",
            "{{.Id}} {{.Name}} {{.State.Status}} {{.State.StartedAt}} {{.State.FinishedAt}} {{.RestartCount}}",
        ];
        a.extend(ids.iter().map(String::as_str));
        let mut v: Vec<String> = docker_ok(&a).lines().map(str::to_string).collect();
        v.sort();
        v
    }

    pub fn statuses(ids: &[String]) -> Vec<String> {
        if ids.is_empty() {
            return vec![];
        }
        let mut a = vec!["inspect", "-f", "{{.State.Status}}"];
        a.extend(ids.iter().map(String::as_str));
        docker_ok(&a).lines().map(str::to_string).collect()
    }

    /// The decoys outside P: sheet and neighbour containers.
    pub fn others(&self) -> Vec<String> {
        let mut ids = Self::ids_of_project(&self.neighbour);
        let sheet = docker_ok(&["inspect", "-f", "{{.Id}}", &self.sheet]);
        ids.push(sheet.trim().to_string());
        Self::snap(&ids)
    }

    /// Every volume whose name starts with P (P's own, the neighbour's,
    /// the decoy and any archive).
    pub fn volumes(&self) -> BTreeSet<String> {
        docker_ok(&["volume", "ls", "-q"])
            .lines()
            .filter(|v| v.starts_with(&self.project))
            .map(str::to_string)
            .collect()
    }

    pub fn networks(&self) -> BTreeSet<String> {
        docker_ok(&[
            "network",
            "ls",
            "--no-trunc",
            "--format",
            "{{.ID}} {{.Name}}",
        ])
        .lines()
        .filter(|n| {
            n.split(' ')
                .nth(1)
                .is_some_and(|x| x.starts_with(&self.project))
        })
        .map(str::to_string)
        .collect()
    }

    pub fn volume_exists(name: &str) -> bool {
        docker(&["volume", "inspect", name]).code == Some(0)
    }

    pub fn labels(volume: &str) -> BTreeMap<String, String> {
        docker_ok(&[
            "volume",
            "inspect",
            "-f",
            "{{range $k, $v := .Labels}}{{$k}}={{$v}}\n{{end}}",
            volume,
        ])
        .lines()
        .filter_map(|l| {
            l.split_once('=')
                .map(|(k, v)| (k.to_string(), v.to_string()))
        })
        .collect()
    }

    /// File names of the state dir with content and mtime.
    pub fn state_snap(dir: &Path) -> BTreeMap<String, (Vec<u8>, std::time::SystemTime)> {
        let mut m = BTreeMap::new();
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                let md = fs::metadata(&p).unwrap();
                m.insert(
                    e.file_name().to_string_lossy().into_owned(),
                    (fs::read(&p).unwrap_or_default(), md.modified().unwrap()),
                );
            }
        }
        m
    }

    pub fn switched_back(&self) -> Option<Vec<String>> {
        fs::read_to_string(self.state.join("switched-back"))
            .ok()
            .map(|s| s.lines().map(str::to_string).collect())
    }

    /// Sorted manifest of a volume, mounted read-only: type, mode, uid, gid,
    /// size, (mtime), path, then sha256 of every regular file.
    pub fn manifest(volume: &str, with_mtime: bool) -> String {
        let fmt = if with_mtime {
            "%F|%a|%u|%g|%s|%Y|%n"
        } else {
            "%F|%a|%u|%g|%s|%n"
        };
        let script = format!(
            "cd /d && find . -exec stat -c '{fmt}' {{}} + | LC_ALL=C sort && find . -type f -exec sha256sum {{}} + | LC_ALL=C sort -k2"
        );
        let mnt = format!("{volume}:/d:ro");
        docker_ok(&[
            "run",
            "--rm",
            "--network",
            "none",
            "--entrypoint",
            "sh",
            "-v",
            &mnt,
            &images().pg,
            "-c",
            &script,
        ])
    }

    /// Reads the marker from `volume` with a throwaway postgres:16 on it.
    pub fn read_marker(&self, volume: &str) -> String {
        let name = format!("{}-reader-{}", self.project, uniq());
        self.extra_containers.borrow_mut().push(name.clone());
        let mnt = format!("{volume}:/var/lib/postgresql/data");
        docker_ok(&[
            "run",
            "-d",
            "--name",
            &name,
            "--network",
            "none",
            "-v",
            &mnt,
            &images().pg,
        ]);
        let deadline = Instant::now() + Duration::from_secs(90);
        let val = loop {
            let r = docker(&[
                "exec",
                &name,
                "psql",
                "-U",
                "postgres",
                "-Atc",
                "SELECT v FROM holdout_marker",
            ]);
            if r.code == Some(0) {
                break r.stdout.trim().to_string();
            }
            if Instant::now() > deadline {
                let logs = docker(&["logs", &name]);
                panic!(
                    "could not read the marker from {volume}\n{}\n--- logs\n{}",
                    r.show(),
                    logs.show()
                );
            }
            std::thread::sleep(Duration::from_millis(500));
        };
        let _ = docker(&["rm", "-f", &name]);
        val
    }

    fn write_wrapper(&self, inject: &Inject) -> PathBuf {
        let n = uniq();
        let dir = self.work.path().join(format!("wrap-{n}"));
        fs::create_dir_all(&dir).unwrap();
        let (nth, arch) = match &inject.fail_nth_run_naming {
            Some((k, a)) => (*k, a.clone()),
            None => (0, String::new()),
        };
        let body = format!(
            r#"#!/usr/bin/env bash
{{ printf '%s\037' "$@"; printf '\036'; }} >> '{log}'
nth={nth}
arch='{arch}'
if [ "$nth" -gt 0 ]; then
  is_run=0
  [ "${{1:-}}" = run ] && is_run=1
  [ "${{1:-}}" = container ] && [ "${{2:-}}" = run ] && is_run=1
  if [ "$is_run" = 1 ]; then
    for a in "$@"; do
      case "$a" in
        *"$arch"*)
          c=$(cat '{cnt}' 2>/dev/null || echo 0); c=$((c+1)); echo "$c" > '{cnt}'
          if [ "$c" -eq "$nth" ]; then
            : > '{hit}'
            echo "holdout: injected docker run failure" >&2
            exit 1
          fi
          break;;
      esac
    done
  fi
fi
exec '{real}' "$@"
"#,
            log = self.calls_log().display(),
            cnt = dir.join("count").display(),
            hit = dir.join("injected").display(),
            real = images().docker,
        );
        let p = dir.join("docker");
        fs::write(&p, body).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        dir
    }

    pub fn calls_log(&self) -> PathBuf {
        self.work.path().join("docker.calls")
    }

    pub fn clear_calls(&self) {
        let _ = fs::remove_file(self.calls_log());
    }

    pub fn calls(&self) -> Vec<Vec<String>> {
        let raw = fs::read_to_string(self.calls_log()).unwrap_or_default();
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

    /// Runs the real `ops/pc-deploy/switch-back.sh` from the repo root with
    /// `--project P --compose-file F --state-dir S` plus `extra`. Returns the
    /// run and whether an injected failure fired.
    pub fn switch_back(&self, extra: &[&str], inject: &Inject) -> (Run, bool) {
        self.switch_back_with(&self.project, &self.state, extra, inject)
    }

    pub fn switch_back_with(
        &self,
        project: &str,
        state: &Path,
        extra: &[&str],
        inject: &Inject,
    ) -> (Run, bool) {
        let wrap = self.write_wrapper(inject);
        let path = format!(
            "{}:{}",
            wrap.display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut cmd = Command::new("bash");
        cmd.arg(repo_root().join(SCRIPT))
            .args(["--project", project])
            .arg("--compose-file")
            .arg(&self.compose)
            .arg("--state-dir")
            .arg(state)
            .args(extra)
            .current_dir(repo_root())
            .env("PATH", path);
        let r = run_cmd(cmd, 600);
        (r, wrap.join("injected").exists())
    }

    /// Runs the real stop.sh on P.
    pub fn stop_sh(&self) -> Run {
        let mut cmd = Command::new("bash");
        cmd.arg(repo_root().join(STOP))
            .args(["--project", &self.project])
            .arg("--compose-file")
            .arg(&self.compose)
            .arg("--state-dir")
            .arg(&self.state)
            .current_dir(repo_root());
        run_cmd(cmd, 300)
    }

    /// Brings up an extra Compose project for this test (torn down on drop).
    pub fn extra_project(&self, suffix: &str, yaml: &str) -> String {
        let name = format!("{}-{suffix}", self.project);
        let f = self.work.path().join(format!("{suffix}.yaml"));
        fs::write(&f, yaml.replace("@NAME@", &name)).unwrap();
        self.extra_projects
            .borrow_mut()
            .push((name.clone(), f.clone()));
        self.compose_cmd(&name, &f, &["up", "-d", "--quiet-pull"]);
        name
    }

    pub fn track_volume(&self, v: &str) {
        self.extra_volumes.borrow_mut().push(v.to_string());
    }
}

impl Drop for Stack {
    fn drop(&mut self) {
        let mut projects = vec![
            (self.project.clone(), self.compose.clone()),
            (self.neighbour.clone(), self.nb_compose.clone()),
        ];
        projects.extend(self.extra_projects.borrow().iter().cloned());
        for c in self.extra_containers.borrow().iter() {
            let _ = docker(&["rm", "-f", c]);
        }
        let _ = docker(&["rm", "-f", &self.sheet]);
        for (p, f) in &projects {
            let f = f.display().to_string();
            let _ = docker(&[
                "compose",
                "-p",
                p,
                "-f",
                &f,
                "down",
                "-v",
                "--remove-orphans",
                "-t",
                "2",
            ]);
        }
        // Archives the script made from P's pgdata, by exact label.
        let made = docker(&[
            "volume",
            "ls",
            "-q",
            "--filter",
            &format!("label=toolaah.switch-back.source={}", self.pgdata()),
        ]);
        let mut vols: Vec<String> = made.stdout.lines().map(str::to_string).collect();
        vols.extend(self.extra_volumes.borrow().iter().cloned());
        vols.push(self.decoy_volume.clone());
        vols.push(self.pgdata());
        vols.push(self.waqueue());
        for v in vols {
            if v.starts_with(&self.project) {
                let _ = docker(&["volume", "rm", "-f", &v]);
            }
        }
    }
}

/// One parsed `docker run` from the wrapper log.
pub struct RunCall {
    pub args: Vec<String>,
    /// (source, read_only)
    pub mounts: Vec<(String, bool)>,
}

pub fn subcommand(call: &[String]) -> Vec<&str> {
    call.iter()
        .map(String::as_str)
        .filter(|a| !a.starts_with('-'))
        .take(2)
        .collect()
}

pub fn run_calls(calls: &[Vec<String>]) -> Vec<RunCall> {
    let mut out = Vec::new();
    for c in calls {
        let is_run = c.first().map(String::as_str) == Some("run")
            || (c.first().map(String::as_str) == Some("container")
                && c.get(1).map(String::as_str) == Some("run"));
        if !is_run {
            continue;
        }
        let mut mounts = Vec::new();
        let mut i = 0;
        while i < c.len() {
            let a = c[i].as_str();
            let vol_spec = if a == "-v" || a == "--volume" {
                i += 1;
                c.get(i).cloned()
            } else {
                a.strip_prefix("--volume=").map(str::to_string)
            };
            if let Some(v) = vol_spec {
                let parts: Vec<&str> = v.split(':').collect();
                let ro = parts
                    .get(2)
                    .is_some_and(|o| o.split(',').any(|x| x == "ro" || x == "readonly"));
                mounts.push((parts[0].to_string(), ro));
            }
            let mnt_spec = if a == "--mount" {
                i += 1;
                c.get(i).cloned()
            } else {
                a.strip_prefix("--mount=").map(str::to_string)
            };
            if let Some(m) = mnt_spec {
                let mut src = String::new();
                let mut ro = false;
                for kv in m.split(',') {
                    let (k, v) = kv.split_once('=').unwrap_or((kv, "true"));
                    match k {
                        "source" | "src" => src = v.to_string(),
                        "readonly" | "ro" => ro = v == "true" || v == "1",
                        _ => {}
                    }
                }
                mounts.push((src, ro));
            }
            i += 1;
        }
        out.push(RunCall {
            args: c.clone(),
            mounts,
        });
    }
    out
}

/// Checks every docker call the script (and stop.sh) made: nothing removed,
/// pulled or brought down; each run that mounts the source or the archive
/// is `--rm`, `--network none`, from the project's postgres image, with the
/// source read-only; and one run copies source (ro) to archive.
pub fn assert_calls_safe(calls: &[Vec<String>], src: &str, arch: &str, expect_copy: bool) {
    let im = images();
    for c in calls {
        let sub = subcommand(c);
        let joined = c.join(" ");
        let bad = matches!(
            sub.as_slice(),
            ["rm", ..]
                | ["rmi", ..]
                | ["pull", ..]
                | ["container", "rm" | "prune"]
                | ["volume", "rm" | "prune"]
                | ["system", "prune"]
                | ["image", "pull" | "rm" | "prune"]
                | ["network", "rm" | "prune"]
        );
        assert!(!bad, "forbidden docker call: docker {joined}");
        if c.first().map(String::as_str) == Some("compose") {
            assert!(
                !c.iter().any(|a| a == "down"
                    || a == "rm"
                    || a == "-v"
                    || a == "--volumes"
                    || a == "kill"),
                "forbidden compose call: docker {joined}"
            );
        }
        assert!(
            !c.iter()
                .any(|a| a == "--pull=always" || a == "always" && joined.contains("--pull")),
            "no image is pulled: docker {joined}"
        );
        assert!(
            !c.iter()
                .any(|a| a.contains("psql") || a.contains("outbound_gate")),
            "no database connection: docker {joined}"
        );
    }
    let runs = run_calls(calls);
    let mut copied = false;
    for r in &runs {
        let touches = r.mounts.iter().any(|(s, _)| s == src || s == arch);
        if !touches {
            continue;
        }
        let j = r.args.join(" ");
        assert!(
            r.args.iter().any(|a| a == "--rm"),
            "a copy/verify container must be --rm: docker {j}"
        );
        for (s, ro) in &r.mounts {
            if s == src {
                assert!(
                    *ro,
                    "the source volume {src} must be mounted read-only at every step: docker {j}"
                );
            }
        }
        let is_copy = r.mounts.iter().any(|(s, ro)| s == src && *ro)
            && r.mounts.iter().any(|(s, _)| s == arch);
        if !is_copy {
            continue;
        }
        copied = true;
        assert!(
            j.contains("--network none")
                || j.contains("--network=none")
                || j.contains("--net none")
                || j.contains("--net=none"),
            "the copy container must run with --network none: docker {j}"
        );
        let id_hex = im.pg_id.trim_start_matches("sha256:");
        assert!(
            r.args.iter().any(|a| a.contains(&im.pg_hex) || (id_hex.len() >= 12 && a.contains(&id_hex[..12]))),
            "the copy container must use the image of the project's own toolaah-postgres ({} / {}): docker {j}",
            im.pg, im.pg_id
        );
    }
    if expect_copy {
        assert!(
            copied,
            "no docker run mounted {src} read-only together with {arch}"
        );
    }
}

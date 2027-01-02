//! A fresh, isolated PC-only stack from a throwaway clone of HEAD.
//!
//! Project `hc214-<pid>-<token>` (P). The clone's Compose file is used as
//! committed, except that core's published loopback port 18080 is swapped
//! for a free loopback port chosen at run time. Site folder, state dir and
//! backup dirs are inside a temp dir. Synthetic `sheets_sa.json` (a fresh
//! throwaway RSA key) and `smtp_password`. WhatsApp only through
//! `toolaah-gowa-stub` (aliased `toolaah-gowa` on the project network)
//! when that image exists locally.
//!
//! Teardown removes only what carries P's Compose project label, plus the
//! stub container by its exact name.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods, // readiness deadlines use the wall clock
    dead_code
)]

use super::support::*;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

pub const SUBNET: &str = "172.31.101.0/24";

pub fn docker(args: &[&str], secs: u64) -> Run {
    let mut c = Command::new("docker");
    c.args(args);
    run_cmd(c, secs)
}

pub fn docker_ok(args: &[&str]) -> String {
    let r = docker(args, 600);
    assert!(r.ok(), "docker {args:?} failed\n{}", r.show());
    r.stdout
}

/// Docker must be there; nothing else may hold the pinned subnet.
pub fn preflight() {
    let v = docker(&["version", "--format", "{{.Server.Version}}"], 60);
    assert!(v.ok(), "these cases need a working Docker (they fail, never skip)\n{}", v.show());
    let ids = docker_ok(&["network", "ls", "-q"]);
    for id in ids.lines().filter(|l| !l.trim().is_empty()) {
        let r = docker(
            &["network", "inspect", "-f", "{{.Name}} {{range .IPAM.Config}}{{.Subnet}} {{end}}", id],
            30,
        );
        if r.ok() && r.stdout.split_whitespace().any(|s| s == SUBNET) {
            panic!(
                "network {} already holds {SUBNET}; another PC-only stack is up. Stop it first.",
                r.stdout.split_whitespace().next().unwrap_or(id)
            );
        }
    }
}

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

/// GET /readyz on 127.0.0.1:<port>; the status code or an error text.
pub fn host_readyz(port: u16) -> Result<u16, String> {
    let mut s = TcpStream::connect_timeout(
        &format!("127.0.0.1:{port}").parse().unwrap(),
        Duration::from_secs(3),
    )
    .map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(b"GET /readyz HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf);
    let line = String::from_utf8_lossy(&buf).lines().next().unwrap_or("").to_string();
    line.split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .ok_or(format!("bad response {line:?}"))
}

pub fn write_private(p: &Path, data: &[u8]) {
    let _ = fs::remove_file(p);
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(p)
        .unwrap();
    f.write_all(data).unwrap();
}

pub struct Stack {
    pub tmp: Tmp,
    pub clone: PathBuf,
    pub project: String,
    pub port: u16,
    pub state: PathBuf,
    pub compose: PathBuf,
    pub secrets: PathBuf,
    pub stub: Option<String>,
    /// Every output this harness saw, for the leak scan.
    pub seen: Vec<String>,
    /// Secret values ever written (current and replaced), by name.
    pub values: Vec<(String, String)>,
}

impl Stack {
    /// Clone HEAD, run `init-site.sh` with its default `--dir`, add the
    /// synthetic secrets. Starts nothing.
    pub fn new() -> Stack {
        preflight();
        let tmp = Tmp::new("stack");
        let clone = tmp.path().join("repo");
        let head = git(&["rev-parse", "HEAD"]).trim().to_string();
        let root = repo_root();
        let mut c = Command::new("git");
        c.args(["clone", "-q", "--shared", "--no-checkout"]).arg(&root).arg(&clone);
        let r = run_cmd(c, 600);
        assert!(r.ok(), "git clone\n{}", r.show());
        git_in(&clone, &["checkout", "-q", "--detach", &head]);
        let project = format!("hc214-{}-{}", std::process::id(), token()).to_lowercase();
        let port = free_port();
        let compose = clone.join(COMPOSE);
        let text = fs::read_to_string(&compose).unwrap();
        let code_hits = text
            .lines()
            .filter(|l| !l.trim_start().starts_with('#') && l.contains("18080"))
            .count();
        assert_eq!(code_hits, 1, "core must publish 127.0.0.1:18080 exactly once in {COMPOSE}");
        let swapped: Vec<String> = text
            .lines()
            .map(|l| {
                if !l.trim_start().starts_with('#') && l.contains("18080") {
                    l.replace("18080", &port.to_string())
                } else {
                    l.to_string()
                }
            })
            .collect();
        fs::write(&compose, swapped.join("\n") + "\n").unwrap();
        let state = tmp.path().join("state");
        fs::create_dir_all(&state).unwrap();
        fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
        let secrets = clone.join("deploy/site/pc-single/secrets");
        let mut st = Stack {
            tmp,
            clone,
            project,
            port,
            state,
            compose,
            secrets,
            stub: None,
            seen: Vec::new(),
            values: Vec::new(),
        };
        let r = st.sh("ops/pc-deploy/init-site.sh", &[], 300);
        assert!(r.ok(), "init-site.sh with the default --dir must succeed\n{}", r.show());
        assert!(
            st.secrets.is_dir(),
            "init-site.sh must default to <repo>/deploy/site/pc-single\n{}",
            r.show()
        );
        st.add_synthetic();
        st
    }

    fn add_synthetic(&mut self) {
        let mut c = Command::new("openssl");
        c.args(["genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048"]);
        let r = run_cmd(c, 120);
        assert!(r.ok(), "openssl genpkey\n{}", r.show());
        let pem = r.stdout;
        let key_id = format!("{}{}", token(), token());
        let sa = serde_json::json!({
            "type": "service_account",
            "project_id": "hc214-synthetic",
            "private_key_id": key_id,
            "private_key": pem,
            "client_email": "hc214@hc214-synthetic.iam.gserviceaccount.com",
            "client_id": "100000000000000000001",
            "auth_uri": "https://accounts.google.com/o/oauth2/auth",
            "token_uri": "https://oauth2.googleapis.com/token"
        });
        write_private(&self.secrets.join("sheets_sa.json"), serde_json::to_string_pretty(&sa).unwrap().as_bytes());
        self.values.push(("sheets_sa.json".into(), key_id));
        if let Some(l) = pem.lines().nth(1) {
            self.values.push(("sheets_sa.json".into(), l.to_string()));
        }
        let smtp = format!("hc214smtp{}", token());
        write_private(&self.secrets.join("smtp_password"), smtp.as_bytes());
        self.values.push(("smtp_password".into(), smtp));
    }

    /// Every current host secret value (trimmed), plus the recorded ones.
    pub fn secret_values(&self) -> Vec<(String, String)> {
        let mut v = self.values.clone();
        for e in fs::read_dir(&self.secrets).unwrap() {
            let p = e.unwrap().path();
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            if name == "sheets_sa.json" {
                continue;
            }
            if let Ok(t) = fs::read_to_string(&p) {
                let t = t.trim().to_string();
                if t.len() >= 8 {
                    v.push((name, t));
                }
            }
        }
        v
    }

    /// `bash <clone>/<rel> args` from the clone root, recorded.
    pub fn sh(&mut self, rel: &str, args: &[&str], secs: u64) -> Run {
        let r = bash_in(&self.clone, rel, args, secs);
        self.seen.push(r.all());
        r
    }

    /// The lifecycle options for this project.
    pub fn life(&self) -> Vec<String> {
        vec![
            "--project".into(),
            self.project.clone(),
            "--compose-file".into(),
            self.compose.to_string_lossy().into_owned(),
            "--state-dir".into(),
            self.state.to_string_lossy().into_owned(),
        ]
    }

    pub fn life_sh(&mut self, rel: &str, extra: &[&str], secs: u64) -> Run {
        let mut a = self.life();
        a.extend(extra.iter().map(|s| s.to_string()));
        let a: Vec<&str> = a.iter().map(String::as_str).collect();
        self.sh(rel, &a, secs)
    }

    /// `ops/pc-deploy/db-run.sh --project P SCRIPT ARGS...`.
    pub fn db_run(&mut self, script: &str, args: &[&str], secs: u64) -> Run {
        let p = self.project.clone();
        let mut a = vec!["--project", p.as_str(), script];
        a.extend_from_slice(args);
        self.sh("ops/pc-deploy/db-run.sh", &a, secs)
    }

    pub fn compose_cmd(&mut self, args: &[&str], secs: u64) -> Run {
        let mut c = Command::new("docker");
        c.args(["compose", "-p", &self.project, "-f"])
            .arg(&self.compose)
            .args(args)
            .current_dir(&self.clone);
        let r = run_cmd(c, secs);
        self.seen.push(r.all());
        r
    }

    pub fn cid(&self, service: &str) -> String {
        let out = docker_ok(&[
            "ps",
            "-aq",
            "--filter",
            &format!("label=com.docker.compose.project={}", self.project),
            "--filter",
            &format!("label=com.docker.compose.service={service}"),
        ]);
        let ids: Vec<&str> = out.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(ids.len(), 1, "expected one {service} container in {}, got {ids:?}", self.project);
        ids[0].to_string()
    }

    pub fn inspect(&self, id: &str, fmt: &str) -> String {
        docker_ok(&["inspect", "-f", fmt, id]).trim().to_string()
    }

    pub fn health(&self, service: &str) -> String {
        self.inspect(&self.cid(service), "{{if .State.Health}}{{.State.Health.Status}}{{else}}none{{end}}")
    }

    /// `<status> <exit code>` of a service container.
    pub fn status(&self, service: &str) -> String {
        self.inspect(&self.cid(service), "{{.State.Status}} {{.State.ExitCode}}")
    }

    pub fn wait_for<F: FnMut(&Stack) -> bool>(&self, what: &str, secs: u64, mut f: F) {
        let start = Instant::now();
        loop {
            if f(self) {
                return;
            }
            if start.elapsed() > Duration::from_secs(secs) {
                panic!("timed out after {secs}s waiting for {what}\n{}", self.ps());
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    pub fn ps(&self) -> String {
        docker(
            &[
                "ps",
                "-a",
                "--filter",
                &format!("label=com.docker.compose.project={}", self.project),
                "--format",
                "{{.Label \"com.docker.compose.service\"}} {{.Status}}",
            ],
            60,
        )
        .stdout
    }

    pub fn wait_health(&self, service: &str, want: &str, secs: u64) {
        self.wait_for(&format!("{service} {want}"), secs, |s| {
            s.cids(service).len() == 1 && s.health(service) == want
        });
    }

    pub fn cids(&self, service: &str) -> Vec<String> {
        docker(
            &[
                "ps",
                "-aq",
                "--filter",
                &format!("label=com.docker.compose.project={}", self.project),
                "--filter",
                &format!("label=com.docker.compose.service={service}"),
            ],
            60,
        )
        .stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(str::to_string)
        .collect()
    }

    pub fn wait_all_healthy(&self, secs: u64) {
        self.wait_for("all three services healthy and secrets-init exited 0", secs, |s| {
            [PG, CORE, BRIDGE]
                .iter()
                .all(|n| s.cids(n).len() == 1 && s.health(n) == "healthy")
                && s.cids(INIT).len() == 1
                && s.status(INIT) == "exited 0"
        });
    }

    /// psql over the Postgres container's local socket as OS user postgres.
    pub fn psql(&self, db: &str, sql: &str) -> String {
        let pg = self.cid(PG);
        let r = docker(&["exec", "-u", "postgres", &pg, "psql", "-X", "-At", "-v", "ON_ERROR_STOP=1", "-d", db, "-c", sql], 120);
        assert!(r.ok(), "psql {sql}\n{}", r.show());
        r.stdout.trim().to_string()
    }

    /// Per-table row counts of a database (user schemas).
    pub fn counts(&self, db: &str) -> BTreeMap<String, i64> {
        let sql = "select format('%I.%I', schemaname, tablename) || ' ' || \
                   (xpath('/row/c/text()', query_to_xml(format('select count(*) as c from %I.%I', schemaname, tablename), false, true, '')))[1]::text \
                   from pg_tables where schemaname not in ('pg_catalog','information_schema') order by 1";
        self.psql(db, sql)
            .lines()
            .filter_map(|l| {
                let (k, v) = l.rsplit_once(' ')?;
                Some((k.to_string(), v.parse().ok()?))
            })
            .collect()
    }

    pub fn image(&self, service: &str) -> String {
        self.inspect(&self.cid(service), "{{.Config.Image}}")
    }

    pub fn network(&self) -> String {
        let out = docker_ok(&[
            "network",
            "ls",
            "--filter",
            &format!("label=com.docker.compose.project={}", self.project),
            "--format",
            "{{.Name}}",
        ]);
        let n: Vec<&str> = out.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(n.len(), 1, "one project network expected: {n:?}");
        n[0].to_string()
    }

    pub fn volume(&self, name: &str) -> String {
        let out = docker_ok(&[
            "volume",
            "ls",
            "-q",
            "--filter",
            &format!("label=com.docker.compose.project={}", self.project),
            "--filter",
            &format!("label=com.docker.compose.volume={name}"),
        ]);
        let v: Vec<&str> = out.lines().filter(|l| !l.trim().is_empty()).collect();
        assert_eq!(v.len(), 1, "one {name} volume expected in {}: {v:?}", self.project);
        v[0].to_string()
    }

    /// Run the gowa stub as `toolaah-gowa` on the project network if the
    /// image exists locally.
    pub fn start_stub(&mut self) {
        if !docker(&["image", "inspect", "toolaah-gowa-stub:test"], 60).ok() {
            return;
        }
        let name = format!("{}-gowa-stub", self.project);
        let net = self.network();
        let r = docker(
            &["run", "-d", "--name", &name, "--network", &net, "--network-alias", "toolaah-gowa", "toolaah-gowa-stub:test"],
            120,
        );
        assert!(r.ok(), "gowa stub\n{}", r.show());
        self.stub = Some(name);
    }

    pub fn logs(&mut self) -> String {
        let r = self.compose_cmd(&["logs", "--no-color"], 300);
        r.all()
    }
}

impl Drop for Stack {
    fn drop(&mut self) {
        if let Some(s) = &self.stub {
            let _ = docker(&["rm", "-f", s], 120);
        }
        let mut c = Command::new("docker");
        c.args(["compose", "-p", &self.project, "-f"])
            .arg(&self.compose)
            .args(["down", "-v", "--remove-orphans", "-t", "5"])
            .current_dir(&self.clone);
        let _ = run_cmd(c, 300);
        let label = format!("label=com.docker.compose.project={}", self.project);
        for id in docker(&["ps", "-aq", "--filter", &label], 60).stdout.lines() {
            let _ = docker(&["rm", "-f", "-v", id.trim()], 60);
        }
        for v in docker(&["volume", "ls", "-q", "--filter", &label], 60).stdout.lines() {
            let _ = docker(&["volume", "rm", "-f", v.trim()], 60);
        }
        for n in docker(&["network", "ls", "-q", "--filter", &label], 60).stdout.lines() {
            let _ = docker(&["network", "rm", n.trim()], 60);
        }
    }
}

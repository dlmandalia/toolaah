//! Real-Docker cases: the pinned images and the self-tests (d01), and a
//! fresh isolated stack end to end (d02).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_methods // readiness deadlines use the wall clock
)]

use super::stack::*;
use super::support::*;
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;

fn in_image(img: &str, entry: &str, args: &[&str]) -> Run {
    let mut a = vec!["run", "--rm", "--network", "none", "--entrypoint", entry, img];
    a.extend_from_slice(args);
    docker(&a, 300)
}

fn sha_in_image(img: &str, path: &str) -> String {
    let r = in_image(img, "sha256sum", &[path]);
    assert!(r.ok(), "{path} must exist in {img}\n{}", r.show());
    r.stdout.split_whitespace().next().unwrap_or("").to_string()
}

/// d01 (R5, R6, R4, R14, R17, R18; AC 5, 11): the committed pins name one
/// local image per service (secrets-init = Postgres), the healthcheck and
/// secrets-init scripts are byte-equal to the repo inside the images, the
/// bridge has curl and a node-owned queue dir, core is distroless
/// `65532:65532` with a working `--healthcheck`, no buildx, the build log
/// is in the evidence, and every listed self-test passes.
#[test]
#[ignore = "needs Docker and the images built by build-images.sh"]
fn d01_images_pins_and_self_tests() {
    preflight();
    let c = compose();
    let lock = lock_lines(&read_repo("ops/pc-deploy/pin/images.lock"));
    let lock_svcs: Vec<&str> = lock.iter().map(|(s, _)| s.as_str()).collect();
    let svcs: BTreeSet<String> = services(&c).keys().cloned().collect();
    assert_eq!(
        lock_svcs.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>(),
        svcs,
        "images.lock must have one line per Compose service"
    );
    assert_eq!(lock_svcs.len(), svcs.len(), "no duplicate lock lines");
    let digest = regex::Regex::new(r"@sha256:[0-9a-f]{64}$").unwrap();
    for (s, img) in &lock {
        assert!(digest.is_match(img) && !img.contains(&"0".repeat(64)), "bad pin {s} {img}");
        assert_eq!(
            svc(&c, s).get("image").and_then(|v| v.as_str()),
            Some(img.as_str()),
            "the Compose image: line of {s} must equal images.lock"
        );
        let r = docker(&["image", "inspect", img], 60);
        assert!(r.ok(), "pinned image {img} must exist locally (run build-images.sh)\n{}", r.show());
    }
    let img = |s: &str| lock.iter().find(|(n, _)| n == s).map(|(_, i)| i.clone()).unwrap_or_else(|| panic!("images.lock has no {s} line"));
    assert_eq!(img(INIT), img(PG), "{INIT} must be pinned to the {PG} image");

    let pg = img(PG);
    assert_eq!(
        sha_in_image(&pg, "/usr/local/bin/check-toolaah-postgres.sh"),
        sha256_file(&repo_root().join("deploy/healthchecks/check-toolaah-postgres.sh")),
        "check-toolaah-postgres.sh must be copied unchanged"
    );
    let want = sha256_file(&repo_root().join("ops/pc-deploy/secrets-init/toolaah-secrets-init"));
    let init = svc(&c, INIT);
    let mut cands: Vec<String> = str_list(init.get("entrypoint"))
        .into_iter()
        .chain(str_list(init.get("command")))
        .filter(|p| p.starts_with('/') && p.ends_with("toolaah-secrets-init"))
        .collect();
    cands.push("/usr/local/bin/toolaah-secrets-init".into());
    assert!(
        cands.iter().any(|p| {
            let r = in_image(&pg, "sha256sum", &[p]);
            r.ok() && r.stdout.starts_with(&want)
        }),
        "the {PG} image must ship ops/pc-deploy/secrets-init/toolaah-secrets-init unchanged at {cands:?}"
    );
    let drop = in_image(&pg, "sh", &["-c", "command -v gosu || command -v setpriv"]);
    assert!(drop.ok(), "the {PG} image must have gosu or setpriv\n{}", drop.show());

    let br = img(BRIDGE);
    let st = in_image(&br, "stat", &["-c", "%U %a", "/var/lib/toolaah/waqueue"]);
    assert!(st.ok() && st.stdout.starts_with("node "), "waqueue must be owned by node\n{}", st.show());
    let curl = in_image(&br, "/usr/bin/curl", &["--version"]);
    assert!(curl.ok(), "/usr/bin/curl must run in the bridge image\n{}", curl.show());
    assert_eq!(
        sha_in_image(&br, "/usr/local/bin/check-toolaah-wa-bridge.sh"),
        sha256_file(&repo_root().join("deploy/healthchecks/check-toolaah-wa-bridge.sh")),
        "check-toolaah-wa-bridge.sh must be copied unchanged"
    );
    let bu = docker_ok(&["image", "inspect", "-f", "{{.Config.User}}", &br]);
    assert!(matches!(bu.trim(), "node" | "node:node"), "bridge USER node, got {bu}");

    let core = img(CORE);
    let cu = docker_ok(&["image", "inspect", "-f", "{{.Config.User}}", &core]);
    assert_eq!(cu.trim(), "65532:65532", "core USER");
    let sh = in_image(&core, "/bin/sh", &["-c", "true"]);
    assert!(!sh.ok(), "core must stay distroless (no /bin/sh)");
    let hc = in_image(&core, "/usr/local/bin/toolaah-core-bin", &["--healthcheck"]);
    assert_eq!(hc.code, Some(1), "core --healthcheck with nothing on 8080 exits 1\n{}", hc.show());
    assert!(
        hc.stderr.lines().any(|l| l.starts_with("toolaah-core-bin: healthcheck: ")),
        "core --healthcheck must print its reason line\n{}",
        hc.show()
    );
    assert!(!docker(&["buildx", "version"], 60).ok(), "buildx must not be installed");
    let log = repo_root().join("evidence/CR-214/build-images.log");
    assert!(
        fs::metadata(&log).map(|m| m.len() > 0).unwrap_or(false),
        "evidence/CR-214/build-images.log must hold the build-images.sh output"
    );

    for t in [
        "deploy/pg-init/test.sh",
        "ops/pc-deploy/test.sh",
        "ops/pc-deploy/test-init-site.sh",
        "ops/pc-deploy/test-lifecycle.sh",
        "ops/pc-deploy/test-switch-back.sh",
        "ops/pc-deploy/pin/test.sh",
        "ops/pc-backup/test.sh",
        "deploy/site/common/test.sh",
    ] {
        let r = bash_repo(t, &[], 3600);
        let out = r.all();
        let fails: Vec<&str> = out.lines().filter(|l| l.contains("FAIL")).collect();
        assert!(r.ok() && fails.is_empty(), "self-test {t} must pass\n{}", r.show());
    }
}

/// d02 (R1, R4-R17; AC 6-9): a fresh isolated stack boots from clean
/// state, serves the DB tools and keeps data and secrets right:
/// - boot: Postgres from a fresh volume, `db-run.sh` migrate + seed, then
///   `start.sh --pin`; all three healthy, secrets-init exited 0, core never
///   restarted, host `/readyz` 200, `status.sh` exit 0;
/// - Postgres: only `postgres` runs the server processes, mounted config
///   (`listen_addresses`, `hba_file`, `config_file`), no published port,
///   core's sessions are `toolaah_app`, no password-less TCP login, the
///   new scram rule works, TCP replication refused;
/// - secrets: host 700/600 owned by the operator (before and after), core
///   and bridge see only their own files, 400, owned by their user, equal
///   to the host files, mounted read-only; Postgres sees only its own;
/// - backup/restore through `db-run.sh` with equal row counts; `upgrade.sh`
///   and `rollback.sh --confirm` complete with the default secrets dir;
/// - stop/start keeps the data and a writable queue; a root-owned file in
///   an existing pgdata is handed back to postgres on start;
/// - unhealthy is reported: core while Postgres is stopped, the bridge
///   while its queue dir is not writable; bridge recovers, core recovers
///   after a core restart (automatic core recovery is CR-215);
/// - secrets-init replaces a stale copy and fails on an empty source;
/// - no secret value appears in any output or container log.
#[test]
#[ignore = "needs Docker and the pinned images; boots a full isolated stack (~10 min)"]
fn d02_fresh_stack_boot_db_backup_restart() {
    run_fresh_stack(false);
}

/// Shared body. require_auto_recovery is true only for the CR-215 holdout.
pub(crate) fn run_fresh_stack(require_auto_recovery: bool) {
    let mut s = Stack::new();
    let me = my_uid();
    let check_host_secrets = |s: &Stack, when: &str| {
        assert_eq!(stat("%a %u", &s.secrets), format!("700 {me}"), "{when}: host secrets dir");
        for e in fs::read_dir(&s.secrets).unwrap() {
            let p = e.unwrap().path();
            assert_eq!(stat("%a %u", &p), format!("600 {me}"), "{when}: {}", p.display());
        }
    };
    check_host_secrets(&s, "after init-site");
    let sec = s.secrets.to_string_lossy().into_owned();

    // Boot Postgres alone on a fresh volume, then the DB tools.
    let r = s.compose_cmd(&["up", "-d", PG], 600);
    assert!(r.ok(), "compose up {PG}\n{}", r.show());
    s.wait_health(PG, "healthy", 300);
    let seed = s.clone.join("ops/pc-deploy/seed.example.json").to_string_lossy().into_owned();
    let m = s.db_run("pc-deploy/migrate.sh", &["--secrets-dir", &sec], 900);
    assert!(m.ok(), "db-run.sh pc-deploy/migrate.sh\n{}", m.show());
    let sd = s.db_run("pc-deploy/seed-settings.sh", &["--secrets-dir", &sec, "--seed-file", &seed], 600);
    assert!(sd.ok(), "db-run.sh pc-deploy/seed-settings.sh\n{}", sd.show());
    s.start_stub();

    let lock = s.clone.join("ops/pc-deploy/pin/images.lock").to_string_lossy().into_owned();
    let st = s.life_sh("ops/pc-deploy/start.sh", &["--pin", &lock], 900);
    assert!(st.ok(), "start.sh --pin\n{}", st.show());
    s.wait_all_healthy(300);
    let core = s.cid(CORE);
    assert_eq!(
        s.inspect(&core, "{{.RestartCount}} {{.State.Running}}"),
        "0 true",
        "core must not have exited (exit 4) or restarted"
    );
    assert_eq!(host_readyz(s.port), Ok(200), "host GET /readyz on 127.0.0.1:{}", s.port);
    let stat_r = s.life_sh("ops/pc-deploy/status.sh", &[], 300);
    assert!(stat_r.ok(), "status.sh must treat secrets-init exited 0 as fine\n{}", stat_r.show());

    // Postgres runs as postgres with the mounted config.
    let pgc = s.cid(PG);
    let pg_uid = docker_ok(&["exec", &pgc, "id", "-u", "postgres"]).trim().to_string();
    let procs = docker_ok(&[
        "exec",
        &pgc,
        "sh",
        "-c",
        "for d in /proc/[0-9]*; do c=$(cat $d/comm 2>/dev/null) || continue; \
         u=$(grep -m1 '^Uid:' $d/status 2>/dev/null | cut -f2) || continue; echo \"$u $c\"; done",
    ]);
    let pg_procs: Vec<&str> = procs.lines().filter(|l| l.split(' ').nth(1).is_some_and(|c| c.starts_with("postgres"))).collect();
    assert!(!pg_procs.is_empty(), "no postgres process found\n{procs}");
    for l in &pg_procs {
        assert!(l.starts_with(&format!("{pg_uid} ")), "a postgres process is not user postgres: {l}");
    }
    assert_eq!(s.psql("toolaah", "show listen_addresses"), "127.0.0.1,172.31.101.10");
    assert_eq!(s.psql("toolaah", "show hba_file"), "/etc/toolaah/pg/pg_hba.conf");
    assert_eq!(s.psql("toolaah", "show config_file"), "/etc/toolaah/pg/postgresql.conf");
    assert!(!s.inspect(&pgc, "{{json .NetworkSettings.Ports}}").contains("HostPort"), "no Postgres port published");
    let core_ips = s.inspect(&core, "{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}");
    let mut sess = String::new();
    for _ in 0..15 {
        sess = s.psql(
            "postgres",
            "select usename || ' ' || host(client_addr) from pg_stat_activity where client_addr is not null",
        );
        if core_ips.split_whitespace().any(|ip| sess.lines().any(|l| l.ends_with(&format!(" {ip}")))) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    let core_sess: Vec<&str> = sess
        .lines()
        .filter(|l| core_ips.split_whitespace().any(|ip| l.ends_with(&format!(" {ip}"))))
        .collect();
    assert!(!core_sess.is_empty(), "core must hold DB sessions ({core_ips})\n{sess}");
    // Core uses the toolaah_app pool plus one dedicated toolaah_mon
    // connection for the ack gate (03-hld-deploy.md:22). Nothing else.
    let core_user = |l: &str| l.split(' ').next().unwrap_or("").to_string();
    for l in &core_sess {
        let u = core_user(l);
        assert!(u == "toolaah_app" || u == "toolaah_mon", "core sessions must be toolaah_app or toolaah_mon: {l}");
    }
    assert!(core_sess.iter().any(|l| core_user(l) == "toolaah_app"), "core must hold a toolaah_app session\n{core_sess:?}");
    let mon = core_sess.iter().filter(|l| core_user(l) == "toolaah_mon").count();
    assert!(mon <= 1, "core must hold at most one toolaah_mon session, found {mon}\n{core_sess:?}");

    // Logins over the project network.
    let net = s.network();
    let pg_img = s.image(PG);
    for user in ["postgres", "toolaah_app"] {
        let r = docker(
            &["run", "--rm", "--network", &net, "--entrypoint", "psql", &pg_img, "-X", "-w", "-h", PG, "-U", user, "-d", "toolaah", "-c", "select 1"],
            120,
        );
        assert!(!r.ok() && r.stderr.contains("password"), "{user} must need a password over TCP (no trust)\n{}", r.show());
    }
    let pp = s.tmp.path().join("pgpass");
    fs::create_dir_all(&pp).unwrap();
    fs::set_permissions(&pp, fs::Permissions::from_mode(0o700)).unwrap();
    let su = fs::read_to_string(s.secrets.join("pg_superuser_password")).unwrap();
    write_private(&pp.join("pgpass"), format!("*:*:*:postgres:{}\n", su.lines().next().unwrap_or("")).as_bytes());
    let gid = run_cmd({ let mut c = std::process::Command::new("id"); c.arg("-g"); c }, 10).stdout.trim().to_string();
    let as_su = |extra: &[&str]| -> Run {
        let mount = format!("{}:/p:ro", pp.display());
        let user = format!("{me}:{gid}");
        let mut a = vec!["run", "--rm", "--network", &net, "--user", &user, "-v", &mount, "-e", "PGPASSFILE=/p/pgpass", "--entrypoint", "psql", &pg_img, "-X", "-w"];
        a.extend_from_slice(extra);
        docker(&a, 120)
    };
    let ok = as_su(&["-h", PG, "-U", "postgres", "-d", "toolaah", "-At", "-c", "select 1"]);
    assert!(ok.ok(), "postgres must log in with scram from 172.31.101.0/24\n{}", ok.show());
    let repl = as_su(&["-At", "-c", "IDENTIFY_SYSTEM", &format!("host={PG} user=postgres dbname=toolaah replication=database")]);
    assert!(!repl.ok(), "replication over the project network must be refused\n{}", repl.show());
    s.seen.push(ok.all());
    s.seen.push(repl.all());

    // Secrets inside the stack.
    let core_uid = "65532:65532".to_string();
    let br = s.cid(BRIDGE);
    let node_ids = format!(
        "{}:{}",
        docker_ok(&["exec", &br, "id", "-u"]).trim(),
        docker_ok(&["exec", &br, "id", "-g"]).trim()
    );
    let check_vol = |s: &Stack, vol_name: &str, want: &[&str], owner: &str| {
        let v = s.volume(vol_name);
        let mount = format!("{v}:/s:ro");
        let r = docker(
            &["run", "--rm", "--network", "none", "-v", &mount, "--entrypoint", "sh", &pg_img, "-c",
              "cd /s && for f in * .[!.]*; do [ -e \"$f\" ] || continue; echo \"$f $(stat -c '%a %u:%g' \"$f\") $(sha256sum \"$f\" | cut -d' ' -f1)\"; done"],
            120,
        );
        assert!(r.ok(), "inspect {vol_name}\n{}", r.show());
        let mut names = BTreeSet::new();
        for l in r.stdout.lines() {
            let f: Vec<&str> = l.split(' ').collect();
            assert_eq!(f.len(), 4, "line {l}");
            names.insert(f[0].to_string());
            assert_eq!(format!("{} {}", f[1], f[2]), format!("400 {owner}"), "{vol_name}/{} mode/owner", f[0]);
            let host = sha256_file(&s.secrets.join(f[0]));
            assert!(f[3] == host, "{vol_name}/{} must equal the host secret (content differs)", f[0]);
        }
        assert_eq!(names, want.iter().map(|x| x.to_string()).collect::<BTreeSet<_>>(), "{vol_name} must hold only its consumer's secrets");
    };
    check_vol(&s, CORE_VOL, CORE_SECRETS, &core_uid);
    check_vol(&s, BRIDGE_VOL, &["core_bridge_token"], &node_ids);
    for (svc_name, vol) in [(CORE, CORE_VOL), (BRIDGE, BRIDGE_VOL)] {
        let id = s.cid(svc_name);
        let want_vol = s.volume(vol);
        let mounts = s.inspect(&id, "{{range .Mounts}}{{.Destination}}|{{.Name}}|{{.RW}};{{end}}");
        assert!(
            mounts.split(';').any(|m| m == format!("/run/secrets|{want_vol}|false")),
            "{svc_name} must mount {vol} read-only at /run/secrets: {mounts}"
        );
    }
    let pg_mounts = s.inspect(&pgc, "{{range .Mounts}}{{.Name}};{{end}}");
    assert!(!pg_mounts.contains(&s.volume(CORE_VOL)) && !pg_mounts.contains(&s.volume(BRIDGE_VOL)), "postgres must not mount consumer secrets");
    let pg_secrets = docker_ok(&["exec", &pgc, "ls", "-A", "/run/secrets"]);
    assert_eq!(pg_secrets.split_whitespace().collect::<Vec<_>>(), ["pg_superuser_password"], "postgres sees only its own secret");
    let br_secrets = docker_ok(&["exec", &br, "ls", "-A", "/run/secrets"]);
    assert_eq!(br_secrets.split_whitespace().collect::<Vec<_>>(), ["core_bridge_token"], "bridge sees only its own secret");
    let q = docker(&["exec", &br, "sh", "-c", "f=/var/lib/toolaah/waqueue/.hc214-$$ && : > \"$f\" && rm -f \"$f\" && id -un"], 60);
    assert!(q.ok() && q.stdout.trim() == "node", "the bridge (node) must write its queue dir\n{}", q.show());

    // Backup and restore through db-run.sh.
    let bdir = s.tmp.path().join("backups");
    fs::create_dir_all(&bdir).unwrap();
    fs::set_permissions(&bdir, fs::Permissions::from_mode(0o700)).unwrap();
    let bd = bdir.to_string_lossy().into_owned();
    let b = s.db_run("pc-backup/backup.sh", &["--secrets-dir", &sec, "--out-dir", &bd], 900);
    assert!(b.ok(), "db-run.sh pc-backup/backup.sh\n{}", b.show());
    let path = b
        .stdout
        .lines()
        .find_map(|l| l.strip_prefix("backup: "))
        .unwrap_or_else(|| panic!("backup.sh must print `backup: <dir>`\n{}", b.show()))
        .trim()
        .to_string();
    let rs = s.db_run("pc-backup/restore.sh", &["--secrets-dir", &sec, "--backup", &path, "--target-db", "hc214_restore"], 900);
    assert!(rs.ok(), "db-run.sh pc-backup/restore.sh\n{}", rs.show());
    let live = s.counts("toolaah");
    assert!(live.keys().any(|k| k.ends_with("schema_migrations")), "migrated tables expected: {live:?}");
    assert_eq!(s.counts("hc214_restore"), live, "restored row counts must equal the live database");
    let migrations = s.psql("toolaah", "select count(*) from schema_migrations");

    // upgrade.sh (backup, migrate) and rollback.sh --confirm with the
    // default --secrets-dir (R12).
    let ub = s.tmp.path().join("upgrade-backups");
    fs::create_dir_all(&ub).unwrap();
    fs::set_permissions(&ub, fs::Permissions::from_mode(0o700)).unwrap();
    let ubs = ub.to_string_lossy().into_owned();
    let up = s.life_sh("ops/pc-deploy/upgrade.sh", &["--pin", &lock, "--backup-dir", &ubs], 1800);
    assert!(
        up.ok() && up.stdout.contains("pre-upgrade backup") && up.all().contains("migrate: done"),
        "upgrade.sh must complete its backup and migrate steps\n{}",
        up.show()
    );
    let rb = s.life_sh("ops/pc-deploy/rollback.sh", &["--confirm"], 1800);
    assert!(rb.ok() && rb.stdout.contains("rollback: done"), "rollback.sh --confirm must complete\n{}", rb.show());
    s.wait_all_healthy(300);
    assert_eq!(s.psql("toolaah", "select count(*) from schema_migrations"), migrations, "rolled-back DB keeps the migrations");

    // stop/start keeps data; a root-owned file in pgdata is handed back.
    let sp = s.life_sh("ops/pc-deploy/stop.sh", &[], 600);
    assert!(sp.ok(), "stop.sh\n{}", sp.show());
    let pgv = s.volume("pgdata");
    let mnt = format!("{pgv}:/d");
    let f = docker(
        &["run", "--rm", "--network", "none", "-u", "0", "-v", &mnt, "--entrypoint", "sh", &pg_img, "-c",
          "f=$(find /d -maxdepth 3 -name PG_VERSION | head -n1) && [ -n \"$f\" ] && chown 0:0 \"$f\" && echo \"$f\""],
        120,
    );
    assert!(f.ok(), "chown a pgdata file to root\n{}", f.show());
    let pgfile = f.stdout.trim().to_string();
    let st2 = s.life_sh("ops/pc-deploy/start.sh", &[], 900);
    assert!(st2.ok(), "start.sh after stop.sh\n{}", st2.show());
    s.wait_all_healthy(300);
    let own = docker(&["run", "--rm", "--network", "none", "-v", &mnt, "--entrypoint", "stat", &pg_img, "-c", "%U", &pgfile], 120);
    assert_eq!(own.stdout.trim(), "postgres", "pg-init must give pgdata entries back to postgres\n{}", own.show());
    assert_eq!(s.psql("toolaah", "select count(*) from schema_migrations"), migrations, "data survives stop/start");
    let r = s.compose_cmd(&["restart"], 600);
    assert!(r.ok(), "compose restart\n{}", r.show());
    s.wait_for("healthy after restart", 300, |s| {
        [PG, CORE, BRIDGE].iter().all(|n| s.health(n) == "healthy")
    });
    assert_eq!(s.psql("toolaah", "select count(*) from schema_migrations"), migrations, "data survives restart");
    let br = s.cid(BRIDGE);
    let q = docker(&["exec", &br, "sh", "-c", "f=/var/lib/toolaah/waqueue/.hc214-$$ && : > \"$f\" && rm -f \"$f\""], 60);
    assert!(q.ok(), "queue dir writable after restart\n{}", q.show());
    assert_eq!(host_readyz(s.port), Ok(200), "readyz after restart");

    // Unhealthy is reported, then recovers.
    let pgc = s.cid(PG);
    docker_ok(&["stop", "-t", "10", &pgc]);
    s.wait_health(CORE, "unhealthy", 300);
    let core_before = s.cid(CORE);
    let started_before = s.inspect(&core_before, "{{.State.StartedAt}}");
    docker_ok(&["start", &pgc]);
    if require_auto_recovery {
        // Moved to CR-215 (#1010), ADR-052 2027-01-01: core recovers by itself.
        s.wait_for("recovered after Postgres restart", 300, |s| {
            [PG, CORE, BRIDGE].iter().all(|n| s.health(n) == "healthy")
        });
        assert_eq!(s.cid(CORE), core_before, "core must not be recreated to recover");
        assert_eq!(
            s.inspect(&core_before, "{{.State.StartedAt}}"),
            started_before,
            "core must recover after a Postgres-only restart without restarting"
        );
        assert_eq!(host_readyz(s.port), Ok(200), "readyz after Postgres-only restart");
    } else {
        // CR-214 requires core to report unhealthy while Postgres is stopped.
        // Automatic core recovery is checked by recovery_cr215 (CR-215, #1010).
        s.wait_health(PG, "healthy", 300);
        let r = s.compose_cmd(&["restart", CORE], 600);
        assert!(r.ok(), "compose restart core after Postgres-only restart\n{}", r.show());
        s.wait_for("healthy after Postgres start and core restart", 300, |s| {
            [PG, CORE, BRIDGE].iter().all(|n| s.health(n) == "healthy")
        });
    }
    let mode = docker_ok(&["exec", &br, "stat", "-c", "%a", "/var/lib/toolaah/waqueue"]).trim().to_string();
    docker_ok(&["exec", "-u", "0", &br, "chmod", "0555", "/var/lib/toolaah/waqueue"]);
    s.wait_health(BRIDGE, "unhealthy", 300);
    docker_ok(&["exec", "-u", "0", &br, "chmod", &mode, "/var/lib/toolaah/waqueue"]);
    s.wait_health(BRIDGE, "healthy", 300);

    // secrets-init replaces a stale copy and refuses an empty source.
    let smtp = s.secrets.join("smtp_password");
    let newv = format!("hc214smtp2{}", token());
    write_private(&smtp, newv.as_bytes());
    s.values.push(("smtp_password".into(), newv));
    let r = s.compose_cmd(&["up", "-d", "--no-deps", "--force-recreate", INIT], 600);
    assert!(r.ok(), "re-run {INIT}\n{}", r.show());
    s.wait_for("secrets-init to exit", 180, |s| s.status(INIT).starts_with("exited"));
    assert_eq!(s.status(INIT), "exited 0", "secrets-init re-run");
    check_vol(&s, CORE_VOL, CORE_SECRETS, &core_uid);
    write_private(&smtp, b"");
    let r = s.compose_cmd(&["up", "-d", "--no-deps", "--force-recreate", INIT], 600);
    s.seen.push(r.all());
    s.wait_for("secrets-init to exit", 180, |s| s.status(INIT).starts_with("exited"));
    assert_ne!(s.status(INIT), "exited 0", "secrets-init must fail on an empty source");

    // Nothing leaked.
    check_host_secrets(&s, "at the end");
    let logs = s.logs();
    s.seen.push(logs);
    let all = s.seen.join("\n");
    let vals = s.secret_values();
    let leaked: Vec<&String> = vals.iter().filter(|(_, v)| all.contains(v.as_str())).map(|(n, _)| n).collect();
    assert!(leaked.is_empty(), "secret values of {leaked:?} appear in script output or container logs ({} checked)", vals.len());
}

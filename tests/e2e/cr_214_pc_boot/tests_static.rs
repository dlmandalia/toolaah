//! Static checks: the PC-only Compose file, the Dockerfiles, the site
//! folder (#1000), the docs, the repo's own static checkers, the
//! compose-rules secret-volume rules and the pg-init self-test.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::support::*;
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;

/// s01 (R8, R2; AC 4): Postgres runs with the mounted config through the
/// `--` pass-through, no `listen_addresses` in any command, no Postgres
/// port, every published port on loopback, the two config files mounted,
/// and core's `db.url` still names `toolaah_app`.
#[test]
fn s01_pg_command_mounted_config_no_port() {
    let c = compose();
    let pg = svc(&c, PG);
    let cmd = str_list(pg.get("command"));
    assert_eq!(
        cmd,
        [
            "--config",
            "/etc/toolaah/site.toml",
            "--",
            "-c",
            "config_file=/etc/toolaah/pg/postgresql.conf",
            "-c",
            "max_wal_senders=0"
        ],
        "{PG} command must be exactly the R8 list"
    );
    for (name, s) in services(&c) {
        for key in ["command", "entrypoint"] {
            let joined = str_list(s.get(key)).join(" ");
            assert!(
                !joined.contains("listen_addresses"),
                "{name} {key} must not set listen_addresses (bind-check CR-111): {joined}"
            );
        }
        for p in s.get("ports").and_then(|p| p.as_array()).cloned().unwrap_or_default() {
            let ok = match &p {
                Value::String(t) => t.starts_with("127.0.0.1:"),
                Value::Object(o) => o.get("host_ip").and_then(|v| v.as_str()) == Some("127.0.0.1"),
                _ => false,
            };
            assert!(ok, "{name} publishes a port not bound to 127.0.0.1: {p}");
        }
    }
    let ports = pg.get("ports").and_then(|p| p.as_array()).map(|a| a.len()).unwrap_or(0);
    assert_eq!(ports, 0, "{PG} must publish no port");
    let targets: BTreeSet<String> = pg
        .get("configs")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|x| x.get("target").and_then(|t| t.as_str()).map(str::to_string))
        .collect();
    for t in ["/etc/toolaah/pg/postgresql.conf", "/etc/toolaah/pg/pg_hba.conf"] {
        assert!(targets.contains(t), "{PG} must mount {t} (configs targets: {targets:?})");
    }
    let site: toml::Value = toml::from_str(&read_repo("deploy/site/pc-single/site.toml"))
        .expect("deploy/site/pc-single/site.toml must be valid TOML");
    let url = site
        .get("db")
        .and_then(|d| d.get("url"))
        .and_then(|u| u.as_str())
        .unwrap_or("");
    assert!(
        url.contains("toolaah_app"),
        "core must keep connecting as toolaah_app (db.url = {url:?})"
    );
}

/// s02 (R9; AC 3, 4): the inline pg_hba gains exactly the one PC-only
/// `postgres` scram rule and loses nothing; no `trust` anywhere in it;
/// replication only from container loopback.
#[test]
fn s02_pg_hba_adds_exactly_one_scram_line() {
    let new = hba_content(&compose());
    let old = hba_content(&compose_base());
    assert!(
        !new.to_lowercase().contains("trust"),
        "the Compose pg_hba_conf block must contain no `trust`:\n{new}"
    );
    let mut added = hba_rules(&new);
    let mut removed = hba_rules(&old);
    for r in hba_rules(&old) {
        if let Some(i) = added.iter().position(|x| *x == r) {
            added.remove(i);
        }
    }
    for r in hba_rules(&new) {
        if let Some(i) = removed.iter().position(|x| *x == r) {
            removed.remove(i);
        }
    }
    // ADR-052 (2027-01-01): PC-only single_node has no replication. The only
    // rule that may disappear is the old loopback replicator rule. Also valid
    // once CR-214 itself is the merge base.
    const OLD_REPL: &str = "host replication replicator 127.0.0.1/32 scram-sha-256";
    let old_rules = hba_rules(&old);
    let expected_added: Vec<String> = if old_rules.iter().any(|r| r == NEW_HBA) {
        vec![]
    } else {
        vec![NEW_HBA.to_string()]
    };
    let expected_removed: Vec<String> = if old_rules.iter().any(|r| r == OLD_REPL) {
        vec![OLD_REPL.to_string()]
    } else {
        vec![]
    };
    assert_eq!(
        added, expected_added,
        "only the PC-only pg_hba rule `{NEW_HBA}` may be added"
    );
    assert_eq!(
        removed, expected_removed,
        "only the old replication rule may be removed: {removed:?}"
    );
    assert!(
        hba_rules(&new).iter().any(|r| r == NEW_HBA),
        "the pg_hba rule `{NEW_HBA}` must be present"
    );
    for r in hba_rules(&new) {
        let f: Vec<&str> = r.split(' ').collect();
        if f.len() >= 2 {
            assert!(
                !f[1].split(',').any(|d| d == "replication"),
                "PC-only single_node must have no replication rule: {r}"
            );
        }
        if f.len() >= 4 && f[0] != "local" && f[2].split(',').any(|u| u == "postgres" || u == "all") {
            let method = f.get(4).copied().unwrap_or("");
            assert!(
                method == "scram-sha-256" || method == "reject",
                "a TCP rule for postgres must use scram-sha-256: {r}"
            );
        }
    }
    assert_eq!(
        git(&["diff", &base(), "--", "deploy/pg/pg_hba.conf", "deploy/compose.yaml"]),
        "",
        "deploy/pg/pg_hba.conf and deploy/compose.yaml must stay unchanged"
    );
}

/// s03 (R5, R6, R7, R14; AC 4): every service has a live healthcheck, no
/// base healthcheck was dropped, core uses `--healthcheck`, Postgres runs
/// its script as the OS user `postgres`, the script arguments are kept,
/// and the `depends_on` conditions are as specified (base ones kept).
#[test]
fn s03_healthchecks_live_and_depends_on() {
    let c = compose();
    let b = compose_base();
    let names: BTreeSet<String> = services(&c).keys().cloned().collect();
    assert_eq!(
        names,
        [PG, CORE, BRIDGE, INIT].iter().map(|s| s.to_string()).collect(),
        "the PC-only stack must have exactly the four services"
    );
    for (name, s) in services(&c) {
        assert!(!hc_disabled(&s), "{name} must have a live healthcheck (not missing, disabled or NONE)");
    }
    assert_eq!(
        hc_test(&svc(&c, CORE)),
        ["CMD", "/usr/local/bin/toolaah-core-bin", "--healthcheck"],
        "core healthcheck must be the native probe"
    );
    let tail_after = |t: &[String], script: &str| -> Option<Vec<String>> {
        t.iter().position(|x| x == script).map(|i| t[i + 1..].to_vec())
    };
    let pg_script = "/usr/local/bin/check-toolaah-postgres.sh";
    let pt = hc_test(&svc(&c, PG));
    assert_eq!(pt.first().map(String::as_str), Some("CMD"), "{PG} healthcheck must be exec form: {pt:?}");
    let i = pt
        .iter()
        .position(|x| x == pg_script)
        .unwrap_or_else(|| panic!("{PG} healthcheck must run {pg_script}: {pt:?}"));
    let before = &pt[1..i];
    let tool = before.first().map(|t| t.rsplit('/').next().unwrap_or("")).unwrap_or("");
    assert!(
        ["gosu", "setpriv", "runuser", "su-exec"].contains(&tool)
            && before.iter().any(|x| x == "postgres" || x.contains("=postgres")),
        "{PG} healthcheck must run the script as OS user postgres through a drop tool: {pt:?}"
    );
    assert_eq!(
        tail_after(&pt, pg_script),
        tail_after(&hc_test(&svc(&b, PG)), pg_script),
        "{PG} healthcheck script arguments must be kept as in the base"
    );
    let br_script = "/usr/local/bin/check-toolaah-wa-bridge.sh";
    let bt = hc_test(&svc(&c, BRIDGE));
    assert!(bt.iter().any(|x| x.contains(br_script)), "{BRIDGE} healthcheck must run {br_script}: {bt:?}");
    if let Some(old_tail) = tail_after(&hc_test(&svc(&b, BRIDGE)), br_script) {
        assert_eq!(tail_after(&bt, br_script), Some(old_tail), "{BRIDGE} healthcheck arguments kept");
    }
    for (name, s) in services(&b) {
        if !hc_disabled(&s) {
            assert!(!hc_disabled(&svc(&c, &name)), "{name} healthcheck was removed");
        }
        let now = depends(&svc(&c, &name));
        for (dep, cond) in depends(&s) {
            assert_eq!(now.get(&dep), Some(&cond), "{name} must keep depends_on {dep}: {cond}");
        }
    }
    let core = depends(&svc(&c, CORE));
    assert_eq!(core.get(PG).map(String::as_str), Some("service_healthy"), "core depends_on postgres");
    assert_eq!(
        core.get(INIT).map(String::as_str),
        Some("service_completed_successfully"),
        "core depends_on {INIT}"
    );
    assert_eq!(
        depends(&svc(&c, BRIDGE)).get(INIT).map(String::as_str),
        Some("service_completed_successfully"),
        "bridge depends_on {INIT}"
    );
}

/// s04 (R14, R15, R12): `toolaah-secrets-init` is a one-shot from the
/// Postgres image with exactly the five Compose secrets, writes the two
/// volumes, and each consumer mounts only its own volume read-only at
/// `/run/secrets` with no Compose `secrets:`. Postgres keeps only its
/// superuser secret. Secrets stay under `./site/pc-single/secrets/`.
#[test]
fn s04_secrets_init_wiring_each_service_own_secrets() {
    let c = compose();
    let init = svc(&c, INIT);
    let pg = svc(&c, PG);
    assert_eq!(
        init.get("image"),
        pg.get("image"),
        "{INIT} must use the {PG} image"
    );
    assert_eq!(
        init.get("restart").and_then(|v| v.as_str()),
        Some("no"),
        "{INIT} must have restart: \"no\""
    );
    let user = init.get("user").and_then(|v| v.as_str()).unwrap_or("0");
    assert!(["0", "root", "0:0", "root:root"].contains(&user), "{INIT} must run as root, got {user}");
    assert_eq!(
        secret_names(&init),
        CORE_SECRETS.iter().map(|s| s.to_string()).collect(),
        "{INIT} must mount exactly the five consumer secrets"
    );
    let vols = |s: &Value| -> Vec<Mount> { mounts(s).into_iter().filter(|m| m.kind == "volume").collect() };
    let iv = vols(&init);
    for v in [CORE_VOL, BRIDGE_VOL] {
        assert!(
            iv.iter().any(|m| m.source == v && !m.ro),
            "{INIT} must mount {v} read-write: {iv:?}"
        );
    }
    assert!(
        iv.iter().all(|m| m.source == CORE_VOL || m.source == BRIDGE_VOL),
        "{INIT} must mount no other named volume: {iv:?}"
    );
    for (consumer, own, other) in [(CORE, CORE_VOL, BRIDGE_VOL), (BRIDGE, BRIDGE_VOL, CORE_VOL)] {
        let s = svc(&c, consumer);
        assert!(secret_names(&s).is_empty(), "{consumer} must have no Compose secrets any more");
        let m = mounts(&s);
        assert!(
            m.iter().any(|x| x.source == own && x.target == "/run/secrets" && x.ro),
            "{consumer} must mount {own} read-only at /run/secrets: {m:?}"
        );
        assert!(!m.iter().any(|x| x.source == other), "{consumer} must not mount {other}");
    }
    assert!(
        mounts(&svc(&c, BRIDGE))
            .iter()
            .any(|x| x.source == "waqueue" && x.target == "/var/lib/toolaah/waqueue"),
        "bridge keeps waqueue at /var/lib/toolaah/waqueue"
    );
    assert_eq!(
        secret_names(&pg),
        ["pg_superuser_password".to_string()].into_iter().collect(),
        "{PG} keeps exactly its own Compose secret"
    );
    assert!(
        !mounts(&pg).iter().any(|x| x.source == CORE_VOL || x.source == BRIDGE_VOL),
        "{PG} must not mount a consumer secrets volume"
    );
    let top: BTreeSet<String> = c
        .get("volumes")
        .and_then(|v| v.as_object())
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default();
    for v in ["pgdata", "waqueue", CORE_VOL, BRIDGE_VOL] {
        assert!(top.contains(v), "top-level volume {v} must be declared ({top:?})");
    }
    let secrets = c.get("secrets").and_then(|v| v.as_object()).cloned().unwrap_or_default();
    for n in CORE_SECRETS.iter().chain(["pg_superuser_password"].iter()) {
        let f = secrets
            .get(*n)
            .and_then(|s| s.get("file"))
            .and_then(|f| f.as_str())
            .unwrap_or_else(|| panic!("top-level secret {n} must be a file: secret"));
        assert_eq!(f, format!("./site/pc-single/secrets/{n}"), "secret {n} path (R12)");
    }
    assert!(
        read_repo(COMPOSE).contains("./site/pc-single/site.toml"),
        "Compose keeps the relative ./site/pc-single/site.toml"
    );
}

/// s05 (R20, R21; AC 3, 4, out of scope): ADR-014 holds in the PC-only
/// Compose file, the branch touches only owned paths and the R20 extras,
/// and the protected files are unchanged. Merged-in main commits are not
/// counted (first-parent history only).
#[test]
fn s05_adr014_and_change_scope() {
    let raw = read_repo(COMPOSE);
    for bad in ["environment:", "env_file:", "${"] {
        let hits: Vec<&str> = raw.lines().filter(|l| l.contains(bad)).collect();
        assert!(hits.is_empty(), "{COMPOSE} must not contain {bad:?}: {hits:?}");
    }
    let owned = |p: &str| -> bool {
        const EXACT: &[&str] = &[
            "deploy/compose.pc-only.yaml",
            "deploy/pg-init/toolaah-pg-init",
            "deploy/pg-init/README.md",
            "deploy/pg-init/test.sh",
            "deploy/images/toolaah-postgres/Dockerfile",
            "deploy/images/toolaah-core/Dockerfile",
            "deploy/images/toolaah-wa-bridge/Dockerfile",
            "deploy/images/README.md",
            "deploy/images/pin-check.sh",
            "crates/toolaah-core-bin/src/app.rs",
            "crates/toolaah-core-bin/src/healthcheck.rs",
            "deploy/healthchecks/compose-rules.sh",
            "deploy/healthchecks/test.sh",
            "deploy/healthchecks/README.md",
            "deploy/site/pc-single/site.toml",
        ];
        const PREFIX: &[&str] = &[
            "ops/pc-deploy/",
            "ops/pc-backup/",
            "docs/pc-deploy/",
            "evidence/CR-214/",
            "tests/e2e/cr_214_pc_boot/",
        ];
        EXACT.contains(&p)
            || PREFIX.iter().any(|x| p.starts_with(x))
            // R20: "a new fixture" for deploy/healthchecks/test.sh.
            || (p.starts_with("deploy/healthchecks/")
                && !p.trim_start_matches("deploy/healthchecks/").starts_with("check-"))
    };
    let changed = changed_paths();
    for need in [
        "deploy/compose.pc-only.yaml",
        "crates/toolaah-core-bin/src/healthcheck.rs",
        "ops/pc-deploy/db-run.sh",
        "ops/pc-deploy/secrets-init/toolaah-secrets-init",
        "ops/pc-deploy/pin/images.lock",
        "deploy/site/pc-single/site.toml",
    ] {
        assert!(changed.contains(need), "the branch must add or change {need}");
    }
    assert!(
        changed.iter().any(|p| p.starts_with("evidence/CR-214/")),
        "the branch must add evidence under evidence/CR-214/"
    );
    let outside: Vec<&String> = changed.iter().filter(|p| !owned(p)).collect();
    assert!(
        outside.is_empty(),
        "files outside CR-214 owned_paths and the R20 extras: {outside:?}"
    );
    let protected = [
        "deploy/compose.yaml",
        "deploy/pg/pg_hba.conf",
        "deploy/pg/postgresql.conf",
        "Cargo.lock",
        "crates/toolaah-core-bin/Cargo.toml",
        "crates/toolaah-core-bin/src/lib.rs",
    ];
    for p in protected {
        assert!(!changed.contains(p), "{p} must not change");
    }
    let checks: Vec<&String> = changed
        .iter()
        .filter(|p| p.starts_with("deploy/healthchecks/check-"))
        .collect();
    assert!(checks.is_empty(), "the healthcheck scripts must stay unchanged: {checks:?}");
}

/// Dockerfile instructions with continuations joined and comments cut.
fn instructions(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with('#') && cur.is_empty() {
            continue;
        }
        if t.starts_with('#') {
            continue;
        }
        if let Some(s) = t.strip_suffix('\\') {
            cur.push_str(s);
            cur.push(' ');
            continue;
        }
        cur.push_str(t);
        let full = flat(&cur);
        cur.clear();
        if full.is_empty() {
            continue;
        }
        let (k, v) = full.split_once(' ').unwrap_or((&full, ""));
        out.push((k.to_uppercase(), v.to_string()));
    }
    out
}

fn final_stage(ins: &[(String, String)]) -> Vec<(String, String)> {
    let i = ins.iter().rposition(|(k, _)| k == "FROM").unwrap_or(0);
    ins[i..].to_vec()
}

/// s06 (R4, R5, R6): bridge stays `USER node`, owns the queue dir, ships
/// the check script and a version-pinned curl; Postgres ships its check
/// script and the secrets-init script; core stays distroless `65532`.
#[test]
fn s06_dockerfiles() {
    let br = instructions(&read_repo("deploy/images/toolaah-wa-bridge/Dockerfile"));
    let fin = final_stage(&br);
    let last_user = fin.iter().rev().find(|(k, _)| k == "USER").map(|(_, v)| v.as_str());
    assert!(
        matches!(last_user, Some("node") | Some("node:node")),
        "bridge final USER must be node, got {last_user:?}"
    );
    let runs: Vec<&String> = fin.iter().filter(|(k, _)| k == "RUN").map(|(_, v)| v).collect();
    assert!(
        runs.iter().any(|r| r.contains("/var/lib/toolaah/waqueue") && r.contains("node")),
        "the bridge image must create /var/lib/toolaah/waqueue owned by node"
    );
    let curl_pin = regex::Regex::new(r"(^|\s)curl=[0-9A-Za-z.+~:-]+").unwrap();
    assert!(
        runs.iter().any(|r| r.contains("apt-get") && curl_pin.is_match(r)),
        "the bridge image must apt-install curl with a version pin (curl=<ver>)"
    );
    let copies = |ins: &[(String, String)]| -> String {
        ins.iter()
            .filter(|(k, _)| k == "COPY" || k == "ADD")
            .map(|(_, v)| v.clone())
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(
        copies(&fin).contains("check-toolaah-wa-bridge.sh"),
        "the bridge image must copy check-toolaah-wa-bridge.sh"
    );
    let pg = instructions(&read_repo("deploy/images/toolaah-postgres/Dockerfile"));
    let pgc = copies(&final_stage(&pg));
    assert!(pgc.contains("check-toolaah-postgres.sh"), "postgres image must copy check-toolaah-postgres.sh");
    assert!(pgc.contains("toolaah-secrets-init"), "postgres image must ship toolaah-secrets-init");
    let core = final_stage(&instructions(&read_repo("deploy/images/toolaah-core/Dockerfile")));
    let from = core.first().map(|(_, v)| v.clone()).unwrap_or_default();
    assert!(
        from.starts_with("gcr.io/distroless/static-debian13:nonroot"),
        "core must stay distroless: final FROM {from}"
    );
    let cu = core.iter().rev().find(|(k, _)| k == "USER").map(|(_, v)| v.as_str());
    assert_eq!(cu, Some("65532:65532"), "core final USER");
    assert!(
        repo_root().join("ops/pc-deploy/secrets-init/toolaah-secrets-init").is_file(),
        "ops/pc-deploy/secrets-init/toolaah-secrets-init must exist (R14)"
    );
}

/// s07 (R12, R13; AC 10, #1000): one site folder. No `/etc/toolaah/secrets`
/// in the PC-only ops and docs; the committed site.toml has one `[wa]`
/// table and passes the checker; `init-site.sh` defaults to
/// `deploy/site/pc-single` (run in a scratch mirror of the tree), keeps
/// the committed site.toml, makes 700/600 secrets, and with another
/// `--dir` writes a site.toml with exactly one `[wa]`.
#[test]
fn s07_site_folder_one_default() {
    let mut hits = Vec::new();
    for d in ["ops/pc-deploy", "ops/pc-backup", "docs/pc-deploy"] {
        for rel in git(&["ls-files", "--", d]).lines() {
            if let Ok(t) = fs::read_to_string(repo_root().join(rel)) {
                for (n, l) in t.lines().enumerate() {
                    if l.contains("/etc/toolaah/secrets") {
                        hits.push(format!("{rel}:{}", n + 1));
                    }
                }
            }
        }
    }
    assert!(hits.is_empty(), "/etc/toolaah/secrets must be gone: {hits:?}");

    let site_rel = "deploy/site/pc-single/site.toml";
    let site_txt = read_repo(site_rel);
    let wa_headers = site_txt.lines().filter(|l| l.trim() == "[wa]").count();
    assert_eq!(wa_headers, 1, "{site_rel} must have exactly one [wa] table");
    let site: toml::Value = toml::from_str(&site_txt).expect("site.toml TOML");
    let wa = site.get("wa").and_then(|w| w.as_table()).expect("[wa] table");
    let keys: BTreeSet<&str> = wa.keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        ["core_url", "token_file", "gowa_url", "queue_dir", "outbound_enabled"].into_iter().collect(),
        "[wa] keys must be those init-site.sh writes"
    );
    assert_eq!(wa.get("outbound_enabled").and_then(|v| v.as_bool()), Some(false));
    assert_eq!(wa.get("token_file").and_then(|v| v.as_str()), Some("/run/secrets/core_bridge_token"));
    assert_eq!(wa.get("queue_dir").and_then(|v| v.as_str()), Some("/var/lib/toolaah/waqueue"));
    let chk = bash_in(
        &repo_root(),
        "-c",
        &["python3 -I -B deploy/site/common/check_site.py deploy/site/pc-single/site.toml"],
        120,
    );
    assert!(chk.ok(), "check_site.py must pass on {site_rel}\n{}", chk.show());

    // Scratch mirror of the tree: a wrong default can never write into the
    // worktree or /etc.
    let t = Tmp::new("site");
    let m = t.path().join("repo");
    mirror(&m, &["ops", "deploy", "contracts", "packaging"]);
    let _ = fs::remove_dir_all(m.join("deploy/site/pc-single/secrets"));
    let help = bash_in(&m, "ops/pc-deploy/init-site.sh", &["--help"], 60);
    assert!(
        help.all().contains("deploy/site/pc-single"),
        "init-site.sh --help (or its usage line) must name the deploy/site/pc-single default\n{}",
        help.show()
    );
    assert!(
        !m.join("deploy/site/pc-single/secrets").exists(),
        "init-site.sh --help must create nothing"
    );
    let before = fs::read(m.join(site_rel)).unwrap();
    let r = bash_in(&m, "ops/pc-deploy/init-site.sh", &[], 120);
    assert!(r.ok(), "init-site.sh with the default --dir must succeed\n{}", r.show());
    let sec = m.join("deploy/site/pc-single/secrets");
    assert!(sec.is_dir(), "the default --dir must be <repo>/deploy/site/pc-single\n{}", r.show());
    assert_eq!(stat("%a", &sec), "700", "secrets dir mode");
    let me = my_uid();
    let mut n = 0;
    for e in fs::read_dir(&sec).unwrap() {
        let p = e.unwrap().path();
        assert_eq!(stat("%a %u", &p), format!("600 {me}"), "{} mode/owner", p.display());
        n += 1;
    }
    assert!(n >= 5, "init-site.sh must create the five secrets, found {n}");
    assert_eq!(fs::read(m.join(site_rel)).unwrap(), before, "the committed site.toml is kept");
    let o = t.path().join("other");
    let r2 = bash_in(&m, "ops/pc-deploy/init-site.sh", &["--dir", o.to_str().unwrap()], 120);
    assert!(r2.ok(), "init-site.sh --dir <new> must succeed\n{}", r2.show());
    let made = fs::read_to_string(o.join("site.toml")).expect("site.toml created");
    assert_eq!(
        made.lines().filter(|l| l.trim() == "[wa]").count(),
        1,
        "a new site.toml must not get a second [wa]"
    );
    let _: toml::Value = toml::from_str(&made).expect("created site.toml must be valid TOML");
    let all = format!("{}{}", r.all(), r2.all());
    for e in fs::read_dir(&sec).unwrap() {
        let v = fs::read_to_string(e.unwrap().path()).unwrap();
        let v = v.trim();
        assert!(v.len() < 8 || !all.contains(v), "init-site.sh output must not print a secret value");
    }
}

/// s08 (R19; AC 12): the docs match the fix.
#[test]
fn s08_docs_updated() {
    let rb = read_repo("docs/pc-deploy/RUNBOOK.md");
    for need in ["db-run.sh", "deploy/site/pc-single", "toolaah-secrets-init", "--healthcheck"] {
        assert!(rb.contains(need), "RUNBOOK.md must document {need}");
    }
    let rbf = flat(&rb);
    for gone in ["stops at the backup with exit 5", "fail closed there by design"] {
        assert!(!rbf.contains(gone), "RUNBOOK.md must no longer say the DB runner fails: {gone:?}");
    }
    let forbidden =
        regex::Regex::new(r"^\s*(sudo\s+)?bash\s+ops/(pc-deploy/(migrate|seed-settings)|pc-backup/(backup|restore))\.sh")
            .unwrap();
    for d in [
        "docs/pc-deploy/RUNBOOK.md",
        "docs/pc-deploy/init-site.md",
        "docs/pc-deploy/migrate.md",
        "ops/pc-backup/README.md",
    ] {
        let t = read_repo(d);
        assert!(t.contains("deploy/site/pc-single"), "{d} must use the deploy/site/pc-single folder");
        let mut fence = false;
        for (i, l) in t.lines().enumerate() {
            if l.trim_start().starts_with("```") {
                fence = !fence;
                continue;
            }
            if fence {
                assert!(
                    !forbidden.is_match(l),
                    "{d}:{}: the four DB scripts must be shown only through db-run.sh: {l}",
                    i + 1
                );
            }
        }
    }
    for d in ["docs/pc-deploy/init-site.md", "docs/pc-deploy/migrate.md", "ops/pc-backup/README.md"] {
        assert!(read_repo(d).contains("db-run.sh"), "{d} must show db-run.sh commands");
    }
    let pgr = read_repo("deploy/pg-init/README.md").to_lowercase();
    assert!(pgr.contains("root"), "pg-init README must document the root path");
    assert!(
        pgr.contains("gosu") || pgr.contains("setpriv"),
        "pg-init README must name the drop tool"
    );
    let ir = read_repo("deploy/images/README.md");
    for need in [
        "check-toolaah-postgres.sh",
        "check-toolaah-wa-bridge.sh",
        "curl",
        "/var/lib/toolaah/waqueue",
        "toolaah-secrets-init",
        "--healthcheck",
    ] {
        assert!(ir.contains(need), "deploy/images/README.md must mention {need}");
    }
}

/// s09 (AC 3): the repo's own static checkers pass on the new files.
#[test]
fn s09_repo_checkers_pass() {
    let t = Tmp::new("hba");
    let hba = t.path().join("pg_hba.conf");
    fs::write(&hba, hba_content(&compose())).unwrap();
    let dockerfiles: Vec<String> = fs::read_dir(repo_root().join("deploy/images"))
        .unwrap()
        .filter_map(|e| {
            let p = e.ok()?.path().join("Dockerfile");
            p.is_file().then(|| p.strip_prefix(repo_root()).unwrap().to_string_lossy().into_owned())
        })
        .collect();
    let mut pin_args = vec![COMPOSE.to_string()];
    pin_args.extend(dockerfiles);
    let runs: Vec<(String, Vec<String>)> = vec![
        ("deploy/healthchecks/compose-rules.sh".into(), vec![COMPOSE.into()]),
        ("deploy/healthchecks/compose-rules.sh".into(), vec!["deploy/compose.yaml".into()]),
        ("deploy/healthchecks/test.sh".into(), vec![]),
        (
            "deploy/pg/bind-check.sh".into(),
            vec![COMPOSE.into(), "deploy/pg/postgresql.conf".into(), hba.to_string_lossy().into_owned()],
        ),
        ("deploy/images/test.sh".into(), vec![]),
        ("deploy/images/pin-check.sh".into(), pin_args),
    ];
    for (script, args) in runs {
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        let r = bash_repo(&script, &a, 600);
        assert!(r.ok(), "{script} {args:?} must exit 0\n{}", r.show());
    }
}

/// s10 (R20): compose-rules.sh accepts the two secrets volumes only when
/// each is mounted read-only by its own consumer and read-write only by
/// `toolaah-secrets-init`; the live-healthcheck rule still covers the
/// one-shot; an unknown volume is still refused.
#[test]
fn s10_compose_rules_secret_volume_rules() {
    let base_json = compose();
    svc(&base_json, INIT);
    let t = Tmp::new("rules");
    let check = |tag: &str, v: &Value| -> Run {
        let f = t.path().join(format!("{tag}.yaml"));
        fs::write(&f, json_to_yaml(v)).unwrap();
        bash_repo("deploy/healthchecks/compose-rules.sh", &[f.to_str().unwrap()], 300)
    };
    let ctl = check("control", &base_json);
    assert!(
        ctl.ok(),
        "control: compose-rules.sh must accept the PC-only file re-serialised by PyYAML\n{}",
        ctl.show()
    );
    let set_vols = |v: &mut Value, svc_name: &str, vols: Vec<Value>| {
        v["services"][svc_name]["volumes"] = Value::Array(vols);
    };
    let keep_plus = |v: &Value, svc_name: &str, extra: Value| -> Vec<Value> {
        let mut a = v["services"][svc_name]["volumes"].as_array().cloned().unwrap_or_default();
        a.push(extra);
        a
    };
    let mut cases: Vec<(&str, Value)> = Vec::new();

    let mut m = base_json.clone();
    let a: Vec<Value> = m["services"][CORE]["volumes"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|x| !x.to_string().contains(CORE_VOL))
        .chain([Value::String(format!("{CORE_VOL}:/run/secrets"))])
        .collect();
    set_vols(&mut m, CORE, a);
    cases.push(("core mounts core-secrets read-write", m));

    let mut m = base_json.clone();
    let a = keep_plus(&m, PG, Value::String(format!("{CORE_VOL}:/run/cs:ro")));
    set_vols(&mut m, PG, a);
    cases.push(("postgres mounts core-secrets", m));

    let mut m = base_json.clone();
    let a = keep_plus(&m, BRIDGE, Value::String(format!("{CORE_VOL}:/run/cs:ro")));
    set_vols(&mut m, BRIDGE, a);
    cases.push(("bridge mounts core-secrets", m));

    let mut m = base_json.clone();
    let a = keep_plus(&m, CORE, Value::String(format!("{BRIDGE_VOL}:/run/bs:ro")));
    set_vols(&mut m, CORE, a);
    cases.push(("core mounts bridge-secrets", m));

    let mut m = base_json.clone();
    m["services"][INIT].as_object_mut().unwrap().remove("healthcheck");
    cases.push(("secrets-init without healthcheck", m));

    let mut m = base_json.clone();
    let a = keep_plus(&m, INIT, Value::String("extra-secrets:/out/x".into()));
    set_vols(&mut m, INIT, a);
    m["volumes"]["extra-secrets"] = Value::Null;
    cases.push(("unknown named volume", m));

    for (i, (name, v)) in cases.iter().enumerate() {
        let r = check(&format!("m{i}"), v);
        assert!(
            !r.ok() && !r.timed_out,
            "compose-rules.sh must refuse: {name}\n{}",
            r.show()
        );
    }
    let c2 = check("deploy-compose", &yaml_to_json(&read_repo("deploy/compose.yaml")));
    assert!(c2.ok(), "deploy/compose.yaml (re-serialised) must still pass\n{}", c2.show());
}

/// s11 (R1-R3; AC 1): the pg-init self-test passes, has new root/drop
/// cases, and keeps every PASS case of the base self-test.
#[test]
fn s11_pg_init_selftest_root_cases() {
    let r = bash_repo("deploy/pg-init/test.sh", &[], 600);
    assert!(r.ok(), "deploy/pg-init/test.sh must exit 0\n{}", r.show());
    let out = r.all();
    let fails: Vec<&str> = out.lines().filter(|l| l.contains("FAIL")).collect();
    assert!(fails.is_empty(), "no FAIL lines: {fails:?}");
    let pass: BTreeSet<String> = out
        .lines()
        .filter(|l| l.contains("PASS"))
        .map(flat)
        .collect();
    let rootish: Vec<&String> = pass
        .iter()
        .filter(|l| {
            let x = l.to_lowercase();
            x.contains("root") || x.contains("drop")
        })
        .collect();
    assert!(!rootish.is_empty(), "a PASS case whose name mentions root or drop is required\n{out}");

    let t = Tmp::new("pginit-base");
    let tar = t.path().join("base.tar");
    git(&["archive", "--format=tar", "-o", tar.to_str().unwrap(), &base(), "deploy"]);
    let mut c = std::process::Command::new("tar");
    c.arg("-xf").arg(&tar).arg("-C").arg(t.path());
    assert!(run_cmd(c, 120).ok(), "untar base");
    let rb = bash_in(t.path(), "deploy/pg-init/test.sh", &[], 600);
    assert!(rb.ok(), "the base pg-init self-test must run in a scratch copy\n{}", rb.show());
    let base_pass: BTreeSet<String> = rb
        .all()
        .lines()
        .filter(|l| l.contains("PASS"))
        .map(flat)
        .collect();
    let lost: Vec<&String> = base_pass.difference(&pass).collect();
    assert!(lost.is_empty(), "every existing pg-init case must still pass: {lost:?}");
    assert!(pass.len() > base_pass.len(), "the self-test must gain cases");
}

//! CR-101 static reads of the real deploy files and docs. Requirement / AC
//! in each doc line.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;

use super::support::{COMPOSE, PG_ADDR, PG_CONF, PG_HBA, SUBNET, indent, read_repo, strip_comment};

/// Every entry under any `ports:` key, quotes removed. Panics on a flow
/// sequence (`ports: [..]`), which hides entries from a line read.
fn port_entries(compose: &str) -> Vec<String> {
    let lines: Vec<&str> = compose.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let code = strip_comment(lines[i]);
        if let Some(rest) = code.strip_prefix("ports:") {
            assert!(
                rest.trim().is_empty(),
                "flow-style ports are not allowed: {:?}",
                lines[i]
            );
            let base = indent(lines[i]);
            i += 1;
            while i < lines.len() {
                let l = lines[i];
                let c = strip_comment(l);
                if c.is_empty() {
                    i += 1;
                    continue;
                }
                if indent(l) <= base && !c.starts_with('-') {
                    break;
                }
                if indent(l) < base {
                    break;
                }
                if let Some(item) = c.strip_prefix('-') {
                    out.push(item.trim().trim_matches('"').trim_matches('\'').to_owned());
                } else {
                    // A long-syntax continuation key (published:, host_ip:..).
                    out.push(c.to_owned());
                }
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    out
}

/// The service that owns byte offset `at` in the compose file: the nearest
/// preceding line at the service-key indent (the first key under the
/// top-level `services:`).
fn owner_service(compose: &str, at: usize) -> String {
    let lines: Vec<&str> = compose.lines().collect();
    let top = lines
        .iter()
        .position(|l| strip_comment(l) == "services:" && indent(l) == 0)
        .expect("top-level services: key");
    let svc_indent = lines[top + 1..]
        .iter()
        .find(|l| !strip_comment(l).is_empty())
        .map(|l| indent(l))
        .expect("a service under services:");
    compose[..at]
        .lines()
        .rev()
        .find(|l| indent(l) == svc_indent && !strip_comment(l).is_empty())
        .map(|l| strip_comment(l).to_owned())
        .unwrap_or_default()
}

/// Non-comment, whitespace-normalised `pg_hba.conf` rule lines.
fn hba_rules(hba: &str) -> Vec<Vec<String>> {
    hba.lines()
        .map(strip_comment)
        .filter(|l| !l.is_empty())
        .map(|l| l.split_whitespace().map(str::to_owned).collect())
        .collect()
}

/// R1, AC1: the only published ports are `127.0.0.1:5432:5432` and
/// `127.0.0.1:8080:8080`, each once; no short or long entry is unbound.
#[test]
fn real_compose_ports_are_loopback_only() {
    let compose = read_repo(COMPOSE);
    let entries = port_entries(&compose);
    let want: BTreeSet<String> = ["127.0.0.1:5432:5432", "127.0.0.1:8080:8080"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let got: BTreeSet<String> = entries.iter().cloned().collect();
    assert_eq!(
        got, want,
        "ports entries in {COMPOSE} must be exactly the two loopback publishes; got {entries:?}"
    );
    assert_eq!(entries.len(), 2, "each port published once: {entries:?}");
    // 5432 belongs to toolaah-postgres, 8080 to toolaah-core.
    for (port, svc) in [("127.0.0.1:5432:5432", "toolaah-postgres:"), ("127.0.0.1:8080:8080", "toolaah-core:")] {
        let at = compose.find(port).unwrap();
        assert_eq!(owner_service(&compose, at), svc, "{port} must be published by {svc}");
    }
}

/// R2, AC2: the default network pins `172.31.101.0/24`, Postgres has
/// `ipv4_address: 172.31.101.10` and is the only service with network
/// config, and ADR-014 still holds (no environment, env_file, `${`).
#[test]
fn real_compose_pins_subnet_and_keeps_adr014() {
    let compose = read_repo(COMPOSE);
    let code: Vec<&str> = compose.lines().map(strip_comment).collect();
    assert!(
        code.iter().any(|l| *l == format!("- subnet: {SUBNET}") || *l == format!("subnet: {SUBNET}")),
        "{COMPOSE} must pin subnet {SUBNET}"
    );
    let ipv4: Vec<&&str> = code.iter().filter(|l| l.starts_with("ipv4_address:")).collect();
    assert_eq!(
        ipv4,
        vec![&format!("ipv4_address: {PG_ADDR}").as_str()],
        "exactly one ipv4_address, {PG_ADDR}"
    );
    // ipv4_address sits inside the toolaah-postgres service block.
    let at = compose.find("ipv4_address:").unwrap();
    assert_eq!(owner_service(&compose, at), "toolaah-postgres:");
    // Top-level `networks:` declares `default:`.
    let lines: Vec<&str> = compose.lines().collect();
    let top = lines
        .iter()
        .position(|l| strip_comment(l) == "networks:" && indent(l) == 0)
        .expect("top-level networks: key");
    let next = lines[top + 1..]
        .iter()
        .find(|l| !strip_comment(l).is_empty())
        .unwrap();
    assert_eq!(strip_comment(next), "default:", "networks: must pin default");
    // Per-service `networks:` appears once (toolaah-postgres only).
    let per_service = lines
        .iter()
        .filter(|l| strip_comment(l) == "networks:" && indent(l) > 0)
        .count();
    assert_eq!(per_service, 1, "only toolaah-postgres gets per-service network config");
    // The header comment may name the rule ("No environment, env_file or
    // variable interpolation"); only non-comment text is checked.
    for bad in ["environment", "env_file", "${", "network_mode"] {
        assert!(
            !code.iter().any(|l| l.contains(bad)),
            "{COMPOSE} must not contain {bad:?} outside comments"
        );
    }
}

/// R3, AC3: `listen_addresses = '127.0.0.1,172.31.101.10'`, set once.
#[test]
fn real_postgresql_conf_listen_addresses() {
    let conf = read_repo(PG_CONF);
    let active: Vec<&str> = conf
        .lines()
        .map(strip_comment)
        .filter(|l| l.starts_with("listen_addresses"))
        .collect();
    assert_eq!(
        active,
        vec!["listen_addresses = '127.0.0.1,172.31.101.10'"],
        "{PG_CONF} must set listen_addresses once to loopback plus {PG_ADDR}"
    );
}

/// R4, AC4: exactly the four scram host rules, the two local lines, no
/// `trust` anywhere (comments too), no wide ranges, no `::1`, and the header
/// no longer says "enforced on the host".
#[test]
fn real_pg_hba_is_scram_only_and_narrow() {
    let hba = read_repo(PG_HBA);
    assert!(!hba.contains("trust"), "{PG_HBA} must not contain `trust`, even in comments");
    for bad in [
        "10.0.0.0/8",
        "172.16.0.0/12",
        "192.168.0.0/16",
        "100.64.0.0/10",
        "enforced on the host",
        "0.0.0.0/0",
        "::1",
        "samenet",
        "samehost",
        "md5",
    ] {
        assert!(!hba.contains(bad), "{PG_HBA} must not contain {bad:?}");
    }
    let rules = hba_rules(&hba);
    let hosts: BTreeSet<String> = rules
        .iter()
        .filter(|r| r[0].starts_with("host"))
        .map(|r| r.join(" "))
        .collect();
    let roles = "toolaah_app,toolaah_mon,toolaah_ro,toolaah_ops";
    let want: BTreeSet<String> = [
        format!("host all {roles} {SUBNET} scram-sha-256"),
        format!("host all {roles} 127.0.0.1/32 scram-sha-256"),
        format!("host replication replicator {SUBNET} scram-sha-256"),
        "host replication replicator 127.0.0.1/32 scram-sha-256".to_owned(),
    ]
    .into_iter()
    .collect();
    assert_eq!(hosts, want, "{PG_HBA} host lines");
    assert_eq!(
        rules.iter().filter(|r| r[0].starts_with("host")).count(),
        4,
        "no duplicate host lines"
    );
    let locals: Vec<String> = rules
        .iter()
        .filter(|r| r[0] == "local")
        .map(|r| r.join(" "))
        .collect();
    assert!(
        locals.contains(&"local all postgres peer".to_owned()),
        "keeps `local all postgres peer`: {locals:?}"
    );
    assert!(
        locals
            .iter()
            .any(|l| l.ends_with(" scram-sha-256") && l.contains("toolaah_app")),
        "keeps the local app-role scram line: {locals:?}"
    );
    for l in &locals {
        assert!(
            l.ends_with(" scram-sha-256") || l == "local all postgres peer",
            "local line with a method other than scram or postgres peer: {l}"
        );
    }
    for r in &rules {
        assert!(
            r[0] == "local" || r[0] == "host",
            "unexpected rule type: {}",
            r.join(" ")
        );
    }
    // Header describes the file as it is now.
    let comments: String = hba
        .lines()
        .filter(|l| l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(comments.contains(SUBNET), "header names the pinned subnet");
    assert!(comments.contains("127.0.0.1"), "header names the loopback forward");
    assert!(comments.to_lowercase().contains("tailnet"), "header says how tailnet clients arrive");
}

/// R7, AC10: `deploy/pg/README.md` lists the files, the pinned address
/// pair, the check and its test, and the access rule.
#[test]
fn real_deploy_pg_readme() {
    let r = read_repo("deploy/pg/README.md");
    for want in [
        "postgresql.conf",
        "pg_hba.conf",
        "compose.yaml",
        SUBNET,
        PG_ADDR,
        "bind-check.sh",
        "bash deploy/pg/test.sh",
        "127.0.0.1",
    ] {
        assert!(r.contains(want), "deploy/pg/README.md must mention {want:?}");
    }
    let low = r.to_lowercase();
    assert!(low.contains("tailnet"), "README names the tailnet operator path");
    assert!(low.contains("forward"), "README names the host-side forward");
    assert!(low.contains("lan"), "README says never a LAN bind");
}

/// R8, AC9: README-INSTALL keeps 5 to 8 numbered steps under one `## Steps`
/// and adds a later, non-numbered section naming loopback, the tailnet
/// forward and no LAN bind.
#[test]
fn real_install_readme_access_section() {
    let r = read_repo("packaging/README-INSTALL.md");
    let lines: Vec<&str> = r.lines().collect();
    let steps: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.trim() == "## Steps")
        .map(|(i, _)| i)
        .collect();
    assert_eq!(steps.len(), 1, "exactly one `## Steps`");
    let s = steps[0];
    let end = lines[s + 1..]
        .iter()
        .position(|l| l.starts_with("## "))
        .map(|p| s + 1 + p)
        .unwrap_or(lines.len());
    let numbered = lines[s + 1..end]
        .iter()
        .filter(|l| {
            let t = l.trim_start();
            let d: String = t.chars().take_while(char::is_ascii_digit).collect();
            !d.is_empty() && t[d.len()..].starts_with(". ")
        })
        .count();
    assert!((5..=8).contains(&numbered), "## Steps must keep 5 to 8 numbered steps, got {numbered}");
    // Some `## ` section after Steps carries the access rule.
    let mut found = false;
    let mut i = end;
    while i < lines.len() {
        if lines[i].starts_with("## ") {
            let stop = lines[i + 1..]
                .iter()
                .position(|l| l.starts_with("## "))
                .map(|p| i + 1 + p)
                .unwrap_or(lines.len());
            let body = lines[i..stop].join("\n");
            let low = body.to_lowercase();
            if (body.contains("127.0.0.1") || low.contains("localhost"))
                && low.contains("tailnet")
                && low.contains("lan")
                && body.contains("8080")
                && body.contains("5432")
            {
                found = true;
            }
            i = stop;
        } else {
            i += 1;
        }
    }
    assert!(
        found,
        "README-INSTALL needs a section after ## Steps naming 8080/5432 on 127.0.0.1/localhost, the tailnet path and no LAN bind"
    );
}

/// R9, AC10: the standby README says `host=toolaah-pc port=5432` needs the
/// PC's host-side forward to `127.0.0.1:5432`.
#[test]
fn real_standby_readme_forward_line() {
    let r = read_repo("ops/standby/README.md");
    let hit = r.lines().any(|l| {
        let low = l.to_lowercase();
        l.contains("toolaah-pc") && l.contains("127.0.0.1:5432") && low.contains("forward")
    });
    assert!(
        hit,
        "ops/standby/README.md needs one line tying host=toolaah-pc port=5432 to a forward to 127.0.0.1:5432"
    );
}

/// R11, AC11: evidence files exist and `defects.md` records the three
/// follow-ups (U2.14 check, no live compose up, forward not set up).
#[test]
fn real_evidence_present() {
    let linux = read_repo("evidence/CR-101/linux.log");
    let windows = read_repo("evidence/CR-101/windows.log");
    assert!(linux.contains("PASS"), "linux.log holds the test.sh PASS lines");
    assert!(windows.contains("PASS"), "windows.log holds the test.sh PASS lines");
    assert!(!linux.contains("FAIL"), "linux.log must show no FAIL line");
    assert!(!windows.contains("FAIL"), "windows.log must show no FAIL line");
    let d = read_repo("evidence/CR-101/defects.md");
    let low = d.to_lowercase();
    assert!(d.contains("U2.14"), "defects.md names evidence/U2.14/check.sh");
    assert!(low.contains("compose up"), "defects.md records no live compose up");
    assert!(low.contains("forward"), "defects.md records the forward is not set up");
}

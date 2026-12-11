//! CR-101 runs of `deploy/pg/bind-check.sh` and `deploy/pg/test.sh` on
//! temp copies of the real files, one mutation per case. Requirement / AC
//! in each doc line.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::ffi::OsString;
use std::fs;
use std::process::Command;

use super::support::{
    CHECK_TEST, PG_ADDR, Run, SUBNET, Tmp, Trio, Which, append, check_trio, drop_line, read_repo,
    repo_root, replace_line, run_check, run_check_env, set_listen, stage, sub,
};


type Mutate = fn(&Trio) -> Trio;

fn with_compose(t: &Trio, f: impl Fn(&str) -> String) -> Trio {
    Trio {
        compose: f(&t.compose),
        ..t.clone()
    }
}
fn with_conf(t: &Trio, f: impl Fn(&str) -> String) -> Trio {
    Trio {
        conf: f(&t.conf),
        ..t.clone()
    }
}
fn with_hba(t: &Trio, f: impl Fn(&str) -> String) -> Trio {
    Trio {
        hba: f(&t.hba),
        ..t.clone()
    }
}

/// Rewrites the 8080 short entry as a long-syntax entry with `extra` keys.
fn long_8080(compose: &str, extra: &'static [&'static str]) -> String {
    replace_line(compose, "127.0.0.1:8080:8080", move |ind, _| {
        let mut s = format!("{ind}- target: 8080\n{ind}  published: 8080\n{ind}  protocol: tcp");
        for e in extra {
            s.push('\n');
            s.push_str(ind);
            s.push_str("  ");
            s.push_str(e);
        }
        s
    })
}

/// Swaps the short 5432 publish for `entry` (keeps the dash and indent).
fn short_5432(compose: &str, entry: &'static str) -> String {
    replace_line(compose, "127.0.0.1:5432:5432", move |ind, _| format!("{ind}- {entry}"))
}

/// Moves the pinned pair to another subnet in all three files.
fn move_subnet(t: &Trio, net: &str, addr: &str) -> Trio {
    Trio {
        compose: sub(&sub(&t.compose, SUBNET, net), PG_ADDR, addr),
        conf: sub(&t.conf, PG_ADDR, addr),
        hba: sub(&t.hba, SUBNET, net),
    }
}

fn describe(r: &Run) -> String {
    format!(
        "exit={:?}\n--stdout--\n{}\n--stderr--\n{}",
        r.code, r.stdout, r.stderr
    )
}

/// Runs each case; collects every miss so one run shows them all.
fn expect_reject(cases: &[(&str, Which, Mutate)]) {
    let real = Trio::real();
    let mut misses = Vec::new();
    for (name, which, m) in cases {
        let r = check_trio(&m(&real));
        if r.code != Some(1) {
            misses.push(format!("[{name}] want exit 1\n{}", describe(&r)));
        } else if !r.stderr.contains(which.file_name()) {
            misses.push(format!(
                "[{name}] stderr must name {}\n{}",
                which.file_name(),
                describe(&r)
            ));
        }
    }
    assert!(misses.is_empty(), "{} case(s) not rejected:\n\n{}", misses.len(), misses.join("\n\n"));
}

fn expect_accept(cases: &[(&str, Mutate)]) {
    let real = Trio::real();
    let mut misses = Vec::new();
    for (name, m) in cases {
        let r = check_trio(&m(&real));
        if r.code != Some(0) || !r.stderr.is_empty() {
            misses.push(format!("[{name}] want exit 0, empty stderr\n{}", describe(&r)));
        }
    }
    assert!(misses.is_empty(), "{} case(s) wrongly rejected:\n\n{}", misses.len(), misses.join("\n\n"));
}

/// R5, AC5: the real three files pass with exit 0 and empty stderr, from a
/// fresh dir, with no file written.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn check_real_files_pass() {
    let root = repo_root();
    let r = run_check(&[
        root.join("deploy/compose.yaml").into(),
        root.join("deploy/pg/postgresql.conf").into(),
        root.join("deploy/pg/pg_hba.conf").into(),
    ]);
    assert_eq!(r.code, Some(0), "{}", describe(&r));
    assert!(r.stderr.is_empty(), "{}", describe(&r));
}

/// R5: CRLF copies pass, a path with spaces works, and a CRLF bad copy is
/// still rejected (stripping `\r` must not hide a rule).
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn check_crlf_and_spaced_paths() {
    let real = Trio::real();
    let r = check_trio(&real.crlf());
    assert_eq!(r.code, Some(0), "CRLF copy: {}", describe(&r));
    assert!(r.stderr.is_empty(), "CRLF copy: {}", describe(&r));

    let base = Tmp::new("spaced");
    let spaced = base.path().join("dir with spaces");
    fs::create_dir_all(&spaced).unwrap();
    let [c, p, h] = stage(&spaced, &real);
    let r = run_check(&[c.into(), p.into(), h.into()]);
    assert_eq!(r.code, Some(0), "spaced path: {}", describe(&r));

    let bad = with_conf(&real, |c| set_listen(c, "listen_addresses = '*'")).crlf();
    let r = check_trio(&bad);
    assert_eq!(r.code, Some(1), "CRLF copy with '*': {}", describe(&r));
    assert!(r.stderr.contains("postgresql.conf"), "{}", describe(&r));
}

/// R5, AC7: short-syntax publishes that do not start with `127.0.0.1:`.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn check_rejects_unbound_short_ports() {
    expect_reject(&[
        ("quoted 5432:5432", Which::Compose, |t| with_compose(t, |c| short_5432(c, "\"5432:5432\""))),
        ("unquoted 5432:5432", Which::Compose, |t| with_compose(t, |c| short_5432(c, "5432:5432"))),
        ("0.0.0.0 bind", Which::Compose, |t| with_compose(t, |c| short_5432(c, "\"0.0.0.0:5432:5432\""))),
        ("container-only port", Which::Compose, |t| with_compose(t, |c| short_5432(c, "\"5432\""))),
        ("ipv6 any", Which::Compose, |t| with_compose(t, |c| short_5432(c, "\"[::]:5432:5432\""))),
        ("lan address", Which::Compose, |t| with_compose(t, |c| short_5432(c, "\"192.168.1.20:5432:5432\""))),
        ("127.0.0.10 prefix trap", Which::Compose, |t| {
            with_compose(t, |c| short_5432(c, "\"127.0.0.10:5432:5432\""))
        }),
        ("single-quoted 8080:8080", Which::Compose, |t| {
            with_compose(t, |c| {
                replace_line(c, "127.0.0.1:8080:8080", |ind, _| format!("{ind}- '8080:8080'"))
            })
        }),
        ("extra unbound port on core", Which::Compose, |t| {
            with_compose(t, |c| {
                replace_line(c, "127.0.0.1:8080:8080", |ind, line| format!("{line}\n{ind}- \"9090:9090\""))
            })
        }),
    ]);
}

/// R5: long-syntax entries need `host_ip: 127.0.0.1`.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn check_rejects_long_syntax_without_loopback_host_ip() {
    expect_reject(&[
        ("long, no host_ip", Which::Compose, |t| with_compose(t, |c| long_8080(c, &[]))),
        ("long, host_ip 0.0.0.0", Which::Compose, |t| {
            with_compose(t, |c| long_8080(c, &["host_ip: 0.0.0.0"]))
        }),
        ("long, host_ip lan", Which::Compose, |t| {
            with_compose(t, |c| long_8080(c, &["host_ip: 192.168.1.20"]))
        }),
    ]);
}

/// R5, R6: comments are ignored in the compose file, and a long-syntax
/// entry with `host_ip: 127.0.0.1` is accepted.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn check_accepts_comments_and_loopback_long_syntax() {
    expect_accept(&[
        ("long, host_ip 127.0.0.1", |t| with_compose(t, |c| long_8080(c, &["host_ip: 127.0.0.1"]))),
        ("commented unbound port", |t| {
            with_compose(t, |c| {
                replace_line(c, "127.0.0.1:5432:5432", |ind, line| format!("{line}\n{ind}# - \"5432:5432\""))
            })
        }),
        ("commented listen '*'", |t| with_conf(t, |c| append(c, "#listen_addresses = '*'"))),
        ("listen loopback only", |t| with_conf(t, |c| set_listen(c, "listen_addresses = '127.0.0.1'"))),
        ("trust in a hba comment", |t| with_hba(t, |h| append(h, "# trust is never used here"))),
        ("commented wide trust rule", |t| with_hba(t, |h| append(h, "#host all all 0.0.0.0/0 trust"))),
        ("hostssl on the subnet", |t| {
            with_hba(t, |h| append(h, "hostssl all toolaah_app 172.31.101.0/24 scram-sha-256"))
        }),
    ]);
}

/// R5: the subnet and Postgres address are read from the compose file, so a
/// consistent move to another private /24 passes, and bad pins fail.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn check_reads_subnet_from_compose() {
    expect_accept(&[("moved to 10.20.30.0/24", |t| move_subnet(t, "10.20.30.0/24", "10.20.30.10"))]);
    expect_reject(&[
        ("no subnet pinned", Which::Compose, |t| with_compose(t, |c| drop_line(c, "subnet:"))),
        ("no ipv4_address", Which::Compose, |t| with_compose(t, |c| drop_line(c, "ipv4_address:"))),
        ("subnet is /16", Which::Compose, |t| move_subnet(t, "172.31.0.0/16", "172.31.101.10")),
        ("subnet is public", Which::Compose, |t| move_subnet(t, "8.8.8.0/24", "8.8.8.10")),
        ("ipv4_address outside subnet", Which::Compose, |t| {
            Trio {
                compose: sub(&t.compose, &format!("ipv4_address: {PG_ADDR}"), "ipv4_address: 172.31.102.10"),
                conf: sub(&t.conf, PG_ADDR, "172.31.102.10"),
                hba: t.hba.clone(),
            }
        }),
    ]);
}

/// R5, AC7: `listen_addresses` missing, wildcard, hostname or a stray
/// address; a later override line counts.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn check_rejects_bad_listen_addresses() {
    expect_reject(&[
        ("'*'", Which::Conf, |t| with_conf(t, |c| set_listen(c, "listen_addresses = '*'"))),
        ("'0.0.0.0'", Which::Conf, |t| with_conf(t, |c| set_listen(c, "listen_addresses = '0.0.0.0'"))),
        ("'::'", Which::Conf, |t| with_conf(t, |c| set_listen(c, "listen_addresses = '::'"))),
        ("'localhost'", Which::Conf, |t| with_conf(t, |c| set_listen(c, "listen_addresses = 'localhost'"))),
        ("loopback plus '*'", Which::Conf, |t| {
            with_conf(t, |c| set_listen(c, "listen_addresses = '127.0.0.1,*'"))
        }),
        ("extra lan address", Which::Conf, |t| {
            with_conf(t, |c| set_listen(c, "listen_addresses = '127.0.0.1,172.31.101.10,192.168.1.5'"))
        }),
        ("other subnet address", Which::Conf, |t| {
            with_conf(t, |c| set_listen(c, "listen_addresses = '127.0.0.1,172.31.101.11'"))
        }),
        ("missing", Which::Conf, |t| with_conf(t, |c| drop_line(c, "listen_addresses"))),
        ("only commented", Which::Conf, |t| {
            with_conf(t, |c| set_listen(c, "#listen_addresses = '127.0.0.1,172.31.101.10'"))
        }),
        ("later '*' override", Which::Conf, |t| with_conf(t, |c| append(c, "listen_addresses = '*'"))),
    ]);
}

/// R5, AC7: `trust` on any non-comment line, and host rules wider than the
/// pinned subnet or loopback.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn check_rejects_trust_and_wide_host_rules() {
    expect_reject(&[
        ("host trust 0.0.0.0/0", Which::Hba, |t| with_hba(t, |h| append(h, "host all all 0.0.0.0/0 trust"))),
        ("host trust loopback", Which::Hba, |t| with_hba(t, |h| append(h, "host all all 127.0.0.1/32 trust"))),
        ("local trust", Which::Hba, |t| with_hba(t, |h| append(h, "local all all trust"))),
        ("0.0.0.0/0 scram", Which::Hba, |t| with_hba(t, |h| append(h, "host all all 0.0.0.0/0 scram-sha-256"))),
        ("::/0 scram", Which::Hba, |t| with_hba(t, |h| append(h, "host all all ::/0 scram-sha-256"))),
        ("10/8", Which::Hba, |t| with_hba(t, |h| append(h, "host all all 10.0.0.0/8 scram-sha-256"))),
        ("172.16/12", Which::Hba, |t| with_hba(t, |h| append(h, "host all all 172.16.0.0/12 scram-sha-256"))),
        ("192.168/16", Which::Hba, |t| with_hba(t, |h| append(h, "host all all 192.168.0.0/16 scram-sha-256"))),
        ("100.64/10 replication", Which::Hba, |t| {
            with_hba(t, |h| append(h, "host replication replicator 100.64.0.0/10 scram-sha-256"))
        }),
        ("172.31/16 superset", Which::Hba, |t| {
            with_hba(t, |h| append(h, "host all all 172.31.0.0/16 scram-sha-256"))
        }),
        ("127/8", Which::Hba, |t| with_hba(t, |h| append(h, "host all all 127.0.0.0/8 scram-sha-256"))),
        ("samenet", Which::Hba, |t| with_hba(t, |h| append(h, "host all all samenet scram-sha-256"))),
        ("samehost", Which::Hba, |t| with_hba(t, |h| append(h, "host all all samehost scram-sha-256"))),
        ("address all", Which::Hba, |t| with_hba(t, |h| append(h, "host all all all scram-sha-256"))),
        ("hostname", Which::Hba, |t| with_hba(t, |h| append(h, "host all all toolaah-pc scram-sha-256"))),
        ("address plus netmask", Which::Hba, |t| {
            with_hba(t, |h| append(h, "host all all 172.31.101.0 255.255.255.0 scram-sha-256"))
        }),
        ("hostssl 192.168/16", Which::Hba, |t| {
            with_hba(t, |h| append(h, "hostssl all all 192.168.0.0/16 scram-sha-256"))
        }),
        ("hostnossl 0/0", Which::Hba, |t| with_hba(t, |h| append(h, "hostnossl all all 0.0.0.0/0 scram-sha-256"))),
        ("hostgssenc 10/8", Which::Hba, |t| {
            with_hba(t, |h| append(h, "hostgssenc all all 10.0.0.0/8 scram-sha-256"))
        }),
        ("wide rule with inline comment", Which::Hba, |t| {
            with_hba(t, |h| append(h, "host all all 10.0.0.0/8 scram-sha-256 # office lan"))
        }),
    ]);
}

/// R5: host methods other than scram, and local methods other than scram
/// or `peer` for `postgres`.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn check_rejects_weak_methods() {
    expect_reject(&[
        ("md5 on subnet", Which::Hba, |t| with_hba(t, |h| append(h, "host all all 172.31.101.0/24 md5"))),
        ("password on loopback", Which::Hba, |t| {
            with_hba(t, |h| append(h, "host all all 127.0.0.1/32 password"))
        }),
        ("md5 replication", Which::Hba, |t| {
            with_hba(t, |h| append(h, "host replication replicator 127.0.0.1/32 md5"))
        }),
        ("ident on subnet", Which::Hba, |t| with_hba(t, |h| append(h, "host all all 172.31.101.0/24 ident"))),
        ("local peer for app role", Which::Hba, |t| with_hba(t, |h| append(h, "local all toolaah_app peer"))),
        ("local peer for all", Which::Hba, |t| with_hba(t, |h| append(h, "local all all peer"))),
        ("local md5", Which::Hba, |t| with_hba(t, |h| append(h, "local all toolaah_app md5"))),
        ("existing scram host line downgraded", Which::Hba, |t| {
            with_hba(t, |h| {
                let mut hit = false;
                let out: String = h
                    .split_inclusive('\n')
                    .map(|l| {
                        let f: Vec<&str> = l.split_whitespace().collect();
                        if f.len() == 5 && f[..4] == ["host", "replication", "replicator", "127.0.0.1/32"] {
                            hit = true;
                            l.replace("scram-sha-256", "md5")
                        } else {
                            l.to_owned()
                        }
                    })
                    .collect();
                assert!(hit, "pg_hba.conf has no `host replication replicator 127.0.0.1/32` line");
                out
            })
        }),
    ]);
}

/// R5, R6: wrong argument counts and unreadable files exit 2.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn check_usage_errors_exit_2() {
    let base = Tmp::new("usage");
    let [c, p, h] = stage(base.path(), &Trio::real());
    let missing: OsString = base.path().join("in").join("nope.conf").into();
    let cases: Vec<(&str, Vec<OsString>)> = vec![
        ("no args", vec![]),
        ("one arg", vec![c.clone().into()]),
        ("two args", vec![c.clone().into(), p.clone().into()]),
        ("four args", vec![c.clone().into(), p.clone().into(), h.clone().into(), h.clone().into()]),
        ("missing compose", vec![missing.clone(), p.clone().into(), h.clone().into()]),
        ("missing conf", vec![c.clone().into(), missing.clone(), h.clone().into()]),
        ("missing hba", vec![c.clone().into(), p.clone().into(), missing.clone()]),
        ("directory as hba", vec![c.clone().into(), p.clone().into(), base.path().join("in").into()]),
    ];
    let mut misses = Vec::new();
    for (name, args) in &cases {
        let r = run_check(args);
        if r.code != Some(2) || r.stderr.is_empty() {
            misses.push(format!("[{name}] want exit 2 with a stderr reason\n{}", describe(&r)));
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&h, fs::Permissions::from_mode(0o000)).unwrap();
        // Root reads mode-000 files; only assert when the file is really unreadable.
        if fs::read(&h).is_err() {
            let r = run_check(&[c.clone().into(), p.clone().into(), h.clone().into()]);
            if r.code != Some(2) {
                misses.push(format!("[unreadable hba] want exit 2\n{}", describe(&r)));
            }
        }
        fs::set_permissions(&h, fs::Permissions::from_mode(0o644)).unwrap();
    }
    assert!(misses.is_empty(), "{}", misses.join("\n\n"));
}

/// R5: the check reads no environment variable. Bogus values for names a
/// check might consult change nothing on a good or a bad trio.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn check_ignores_environment() {
    let env: &[(&str, &str)] = &[
        ("COMPOSE_FILE", "/nonexistent/compose.yaml"),
        ("PGDATA", "/nonexistent"),
        ("SUBNET", "0.0.0.0/0"),
        ("PG_ADDR", "0.0.0.0"),
        ("BIND_CHECK_SKIP", "1"),
        ("SKIP", "1"),
        ("TOOLAAH_SITE", "pc"),
        ("CI", "true"),
    ];
    let real = Trio::real();
    let base = Tmp::new("env");
    let [c, p, h] = stage(base.path(), &real);
    let r = run_check_env(&[c.into(), p.into(), h.into()], env);
    assert_eq!(r.code, Some(0), "good trio with bogus env: {}", describe(&r));
    assert!(r.stderr.is_empty(), "{}", describe(&r));

    let bad = with_hba(&real, |h| append(h, "host all all 0.0.0.0/0 trust"));
    let base = Tmp::new("env-bad");
    let [c, p, h] = stage(base.path(), &bad);
    let r = run_check_env(&[c.into(), p.into(), h.into()], env);
    assert_eq!(r.code, Some(1), "bad trio with bogus env: {}", describe(&r));
}

/// R6, AC6: `deploy/pg/test.sh` prints only PASS lines and exits 0, and
/// `deploy/pg/test-fixtures/` holds at least the eleven required bad cases.
#[test]
#[cfg_attr(windows, ignore = "test.sh runs through wsl bash on Windows")]
fn check_own_test_sh_green() {
    let fixtures = repo_root().join("deploy/pg/test-fixtures");
    let n = fs::read_dir(&fixtures)
        .unwrap_or_else(|e| panic!("deploy/pg/test-fixtures must exist: {e}"))
        .count();
    assert!(n >= 11, "need at least 11 fixture entries, got {n}");
    let work = Tmp::new("testsh");
    let out = Command::new("bash")
        .arg(repo_root().join(CHECK_TEST))
        .current_dir(work.path())
        .output()
        .expect("bash");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "test.sh failed\n{stdout}\n{stderr}");
    let lines: Vec<&str> = stdout.lines().filter(|l| !l.trim().is_empty()).collect();
    assert!(lines.len() >= 15, "test.sh should report the real, CRLF, 11 fixture and usage tests; got {}", lines.len());
    for l in &lines {
        assert!(l.starts_with("PASS"), "test.sh printed a non-PASS line: {l}");
    }
}

/// AC8: `deploy/healthchecks/test.sh` still passes, and `compose-rules.sh`
/// raises nothing new on the changed compose file (the top-level and
/// per-service `networks:` keys must not trip it). On origin/main at
/// ab02d80a, `compose-rules.sh deploy/compose.yaml` already exits 1 with two
/// NFR-15 `bind mount ./pg/...` lines (the conf bind mounts); those two are
/// the only reasons tolerated here, so this guard does not demand a fix
/// outside the owned paths, and any other reason fails it.
#[test]
#[cfg_attr(windows, ignore = "compose-rules.sh runs through wsl bash on Windows")]
fn check_compose_rules_still_green() {
    let compose = repo_root().join("deploy/compose.yaml");
    let _ = read_repo("deploy/compose.yaml");
    let work = Tmp::new("rules");
    let out = Command::new("bash")
        .arg(repo_root().join("deploy/healthchecks/test.sh"))
        .current_dir(work.path())
        .output()
        .expect("bash");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(
        out.status.code(),
        Some(0),
        "deploy/healthchecks/test.sh failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!stdout.contains("FAIL"), "deploy/healthchecks/test.sh: {stdout}");

    let out = Command::new("bash")
        .arg(repo_root().join("deploy/healthchecks/compose-rules.sh"))
        .arg(&compose)
        .current_dir(work.path())
        .output()
        .expect("bash");
    let stderr = String::from_utf8_lossy(&out.stderr);
    match out.status.code() {
        Some(0) => {}
        Some(1) => {
            for l in stderr.lines().filter(|l| !l.trim().is_empty()) {
                let known = l.contains("toolaah-postgres: bind mount ./pg/postgresql.conf (NFR-15)")
                    || l.contains("toolaah-postgres: bind mount ./pg/pg_hba.conf (NFR-15)");
                assert!(known, "compose-rules.sh raised a new reason on deploy/compose.yaml: {l}");
            }
        }
        code => panic!("compose-rules.sh exit {code:?} on deploy/compose.yaml:\n{stderr}"),
    }
}

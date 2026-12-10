//! CR-111 R4-R8: the six fixtures, `test.sh`, the README rule list, the
//! script header and the committed evidence logs. Requirement / AC per doc
//! line.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::ffi::OsString;
use std::fs;
use std::process::Command;

use super::support::{
    CHECK, CHECK_TEST, CMD_REASON_PREFIX, COMPOSE, FIXTURES, PG_CONF, PG_HBA, Run, Tmp, all_ok,
    exactly, read_repo, repo_root, run_check,
};

const NEW_FIXTURES: &[&str] = &[
    "postgresql-include.conf",
    "postgresql-include-if-exists.conf",
    "postgresql-include-dir.conf",
    "compose-command-flow.yaml",
    "compose-command-block.yaml",
    "compose-command-string.yaml",
];

/// The comment-free part of a line.
fn code(line: &str) -> &str {
    match line.find('#') {
        Some(i) => &line[..i],
        None => line,
    }
}

/// 1-based line numbers whose comment-free text satisfies `pred`.
fn lines_where(src: &str, pred: impl Fn(&str) -> bool) -> Vec<usize> {
    src.split('\n')
        .enumerate()
        .filter(|(_, l)| pred(code(l)))
        .map(|(i, _)| i + 1)
        .collect()
}

/// The single expected violation tail for a fixture, derived from its text.
fn expected(name: &str, text: &str) -> String {
    if name.starts_with("postgresql-") {
        let directive = match name {
            "postgresql-include.conf" => "include",
            "postgresql-include-if-exists.conf" => "include_if_exists",
            _ => "include_dir",
        };
        let hits = lines_where(text, |c| {
            let w = c.split(|ch: char| ch.is_whitespace() || ch == '=').find(|w| !w.is_empty());
            w.is_some_and(|w| w.eq_ignore_ascii_case(directive))
        });
        assert_eq!(hits.len(), 1, "{name} must hold exactly one active {directive}, got {hits:?}");
        format!("{name}:{}: {directive} directive is not allowed", hits[0])
    } else {
        let service = if name == "compose-command-block.yaml" {
            "toolaah-backup"
        } else {
            "toolaah-postgres"
        };
        let hits = lines_where(text, |c| {
            let l = c.to_ascii_lowercase();
            l.contains("listen_addresses") || l.contains("listen-addresses")
        });
        assert_eq!(hits.len(), 1, "{name} must hold listen_addresses on exactly one line, got {hits:?}");
        format!("{name}:{}: {CMD_REASON_PREFIX}{service}", hits[0])
    }
}

/// Runs the check with `fixture` in its slot and the real files elsewhere.
fn run_fixture(name: &str, path: OsString) -> Run {
    let root = repo_root();
    let (c, p): (OsString, OsString) = if name.starts_with("postgresql-") {
        (root.join(COMPOSE).into(), path)
    } else {
        (path, root.join(PG_CONF).into())
    };
    run_check(&[c, p, root.join(PG_HBA).into()])
}

/// R5, AC3-AC5, AC8: each of the six fixtures exists, starts with the
/// fixture comment, carries what R5 says it carries, and gives exit 1 with
/// exactly one line at the right place, LF and CRLF alike.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn fixture_six_new_rejected_exactly() {
    let mut misses = Vec::new();
    for name in NEW_FIXTURES {
        let rel = format!("{FIXTURES}/{name}");
        let path = repo_root().join(&rel);
        let Ok(raw) = fs::read_to_string(&path) else {
            misses.push(format!("[{name}] missing: {rel}"));
            continue;
        };
        let text = raw.replace("\r\n", "\n");
        if !text.starts_with("# bind-check fixture:") {
            misses.push(format!("[{name}] first line must start `# bind-check fixture:`"));
        }
        let content_ok = match *name {
            "postgresql-include.conf" => {
                text.lines().any(|l| l.trim_start().starts_with("listen_addresses"))
                    && text.lines().any(|l| l.trim_start().starts_with("hba_file"))
                    && text.lines().any(|l| {
                        let t = l.trim_start();
                        t.starts_with('#') && t.trim_start_matches('#').trim_start().starts_with("include 'extra.conf'")
                    })
                    && text.lines().any(|l| l.trim_start().starts_with("include 'extra.conf'"))
            }
            "postgresql-include-if-exists.conf" => {
                text.lines().any(|l| l.trim_start().starts_with("INCLUDE_IF_EXISTS = "))
            }
            "postgresql-include-dir.conf" => text.lines().any(|l| l.trim_start().starts_with("include_dir 'conf.d'")),
            "compose-command-flow.yaml" => text.contains("toolaah-postgres") && text.contains("listen_addresses=*"),
            "compose-command-block.yaml" => {
                text.contains("toolaah-backup")
                    && text.lines().any(|l| code(l).trim() == "- -c")
                    && text.lines().any(|l| code(l).contains("listen_addresses=0.0.0.0"))
            }
            "compose-command-string.yaml" => {
                text.lines().any(|l| code(l).contains("command:") && code(l).contains("--listen-addresses="))
            }
            _ => true,
        };
        if !content_ok {
            misses.push(format!("[{name}] content does not match spec R5"));
        }
        let want = expected(name, &text);
        if let Err(e) = exactly(&run_fixture(name, path.clone().into()), std::slice::from_ref(&want)) {
            misses.push(format!("[{name}] {e}"));
        }
        let tmp = Tmp::new("crlf");
        let crlf = tmp.path().join(name);
        fs::write(&crlf, text.replace('\n', "\r\n")).unwrap();
        let r = run_fixture(name, crlf.into());
        if let Err(e) = exactly(&r, std::slice::from_ref(&want)) {
            misses.push(format!("[{name} CRLF] {e}"));
        } else if r.stderr.contains('\r') {
            misses.push(format!("[{name} CRLF] stderr carries a \\r"));
        }
    }
    all_ok(misses);
}

/// R3, AC2: the real three files still give exit 0 and empty stderr.
#[test]
#[cfg_attr(windows, ignore = "bind-check.sh runs through wsl bash on Windows")]
fn fixture_real_files_still_clean() {
    let root = repo_root();
    let r = run_check(&[
        root.join(COMPOSE).into(),
        root.join(PG_CONF).into(),
        root.join(PG_HBA).into(),
    ]);
    assert_eq!(r.code, Some(0), "{}", r.describe());
    assert!(r.stderr.is_empty(), "{}", r.describe());
}

/// R6, AC1: `test.sh` prints 24 lines, all PASS, exits 0, and has a case
/// for each new fixture.
#[test]
#[cfg_attr(windows, ignore = "test.sh runs through wsl bash on Windows")]
fn test_sh_24_pass_lines() {
    let src = read_repo(CHECK_TEST);
    let missing: Vec<&&str> = NEW_FIXTURES.iter().filter(|f| !src.contains(**f)).collect();
    assert!(missing.is_empty(), "test.sh has no case for {missing:?}");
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
    for l in &lines {
        assert!(l.starts_with("PASS"), "test.sh printed a non-PASS line: {l}");
    }
    assert_eq!(lines.len(), 24, "test.sh must print 18 existing + 6 new PASS lines:\n{stdout}");
}

/// R7, AC9: README heading cites CR-111 and the "It fails when:" list has a
/// bullet for conf include directives and one for a command override.
#[test]
fn docs_readme_lists_new_rules() {
    let readme = read_repo("deploy/pg/README.md");
    let heading = readme.lines().find(|l| l.starts_with("# ")).unwrap_or("");
    assert!(heading.contains("CR-111"), "README heading must cite CR-111: {heading:?}");
    let start = readme.find("It fails when:").expect("README has an `It fails when:` list");
    let rest = &readme[start..];
    let end = rest.find("\n#").unwrap_or(rest.len());
    let mut bullets: Vec<String> = Vec::new();
    for l in rest[..end].lines().skip(1) {
        let t = l.trim_start();
        if let Some(b) = t.strip_prefix("- ") {
            bullets.push(b.to_owned());
        } else if !t.is_empty() && let Some(last) = bullets.last_mut() {
            last.push(' ');
            last.push_str(t);
        }
    }
    let include = bullets.iter().any(|b| {
        !b.contains("pg_hba")
            && b.contains("include")
            && (b.contains("postgresql.conf") || b.contains("include_dir") || b.contains("include_if_exists"))
    });
    let command = bullets.iter().any(|b| {
        b.contains("command") && (b.contains("listen_addresses") || b.contains("listen-addresses"))
    });
    assert!(include, "no `It fails when:` bullet for postgresql.conf include directives: {bullets:#?}");
    assert!(command, "no `It fails when:` bullet for listen_addresses on a command: {bullets:#?}");
}

/// R4: the script header names CR-111.
#[test]
fn docs_check_header_cites_cr111() {
    let src = read_repo(CHECK);
    let head: String = src.lines().take(15).collect::<Vec<_>>().join("\n");
    assert!(head.contains("CR-111"), "bind-check.sh header must mention CR-111");
}

/// R8, AC10: both logs are tracked by git and hold the 24-case run with no
/// FAIL.
#[test]
fn evidence_logs_committed() {
    let out = Command::new("git")
        .args(["ls-files", "evidence/CR-111"])
        .current_dir(repo_root())
        .output()
        .expect("git must be on PATH");
    let listed = String::from_utf8_lossy(&out.stdout);
    let mut misses = Vec::new();
    for log in ["linux.log", "windows.log"] {
        let rel = format!("evidence/CR-111/{log}");
        if !listed.lines().any(|l| l.trim() == rel) {
            misses.push(format!("{rel} is not tracked (needs git add -f)"));
            continue;
        }
        let text = read_repo(&rel);
        let pass = text.lines().filter(|l| l.trim_start().starts_with("PASS")).count();
        if pass < 24 {
            misses.push(format!("{rel}: {pass} PASS lines, want the 24-case run"));
        }
        if text.contains("FAIL") {
            misses.push(format!("{rel} contains FAIL"));
        }
        if !text.lines().next().unwrap_or("").contains("CR-111") {
            misses.push(format!("{rel}: header line must name CR-111"));
        }
    }
    all_ok(misses);
}

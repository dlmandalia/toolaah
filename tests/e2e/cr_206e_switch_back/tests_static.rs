//! Static checks: the script text, the two packaging docs, the self-test,
//! the evidence and the diff scope. Std only, run everywhere.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use super::support::*;
use regex::Regex;
use std::collections::BTreeSet;

/// s01 (req 1, AC 3): bash script; the header carries the shared exit-code
/// table word for word as in `stop.sh` (rows 0 to 5, contiguous), a
/// `switch-back.sh uses` line, and the usage with all four options.
#[test]
fn s01_header_exit_table_matches_stop() {
    let text = read_repo(SCRIPT);
    let first = text.lines().next().unwrap_or("");
    assert!(
        first.starts_with("#!") && first.contains("bash"),
        "{SCRIPT} must start with a bash shebang, got {first:?}"
    );
    let head = header_block(&text);
    let stop_head = header_block(&read_repo(STOP));

    let row = Regex::new(r"^#\s*\|?\s*([0-5])\s*(\||:|-|=|\)|\s)").unwrap();
    let mut start = None;
    let mut end = None;
    let mut want = 0u32;
    for (i, l) in stop_head.iter().enumerate() {
        if let Some(c) = row.captures(l) {
            let code: u32 = c[1].parse().unwrap();
            if code == want {
                if want == 0 {
                    start = Some(i);
                }
                if want == 5 {
                    end = Some(i);
                    break;
                }
                want += 1;
            }
        }
    }
    let (s, e) = match (start, end) {
        (Some(s), Some(e)) => (s, e),
        _ => panic!(
            "could not find exit-code rows 0..5 in the {STOP} header; header was:\n{}",
            stop_head.join("\n")
        ),
    };
    let table: Vec<&String> = stop_head[s..=e].iter().collect();
    let found = head
        .windows(table.len())
        .any(|w| w.iter().zip(&table).all(|(a, b)| a == *b));
    assert!(
        found,
        "{SCRIPT} header must contain the exit-code table of {STOP} word for word:\n{}\n--- {SCRIPT} header:\n{}",
        table.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n"),
        head.join("\n")
    );
    let h = head.join("\n");
    assert!(
        h.contains("switch-back.sh uses"),
        "{SCRIPT} header must have a `switch-back.sh uses ...` line"
    );
    for opt in ["--project", "--compose-file", "--state-dir", "--archive"] {
        assert!(h.contains(opt), "{SCRIPT} header usage must name {opt}");
    }
    assert!(
        h.contains("_switchback_"),
        "{SCRIPT} header must document the default archive name <pgdata volume>_switchback_<stamp>"
    );
}

/// s02 (req 3, req 7, AC 2): no code line removes a container or volume,
/// or connects to the database / touches the WhatsApp gate.
#[test]
fn s02_no_removal_no_db_connection() {
    let text = read_repo(SCRIPT);
    let bad: &[(&str, &str)] = &[
        (r"\bdown\b", "compose down"),
        (r"\bcompose\b[^|;&]*\brm\b", "compose rm"),
        (r"\bcompose\b[^|;&]*\s-v\b", "compose -v"),
        (r"\bdocker\s+(container\s+)?rm\b", "docker rm"),
        (r"\bvolume\s+(rm|remove|prune)\b", "volume rm/prune"),
        (
            r"\b(system|container|image|network|volume)\s+prune\b",
            "prune",
        ),
        (r"--volumes\b", "--volumes"),
        (r"\bdropdb\b|(?i)\bdrop\s+(database|table)\b", "drop"),
        (r"\bpsql\b|\bpg_isready\b", "database connection"),
        (r"outbound_gate|outbound_enabled", "WhatsApp gate"),
        (r"\bcurl\b|\bwget\b", "network client"),
    ];
    let mut hits = Vec::new();
    for (pat, what) in bad {
        let re = Regex::new(pat).unwrap();
        for (n, l) in code_lines(&text) {
            if re.is_match(&l) {
                hits.push(format!("{SCRIPT}:{n}: {what}: {l}"));
            }
        }
    }
    assert!(hits.is_empty(), "forbidden commands:\n{}", hits.join("\n"));
    assert!(
        text.contains("stop.sh"),
        "{SCRIPT} must stop the stack through ops/pc-deploy/stop.sh"
    );
    assert!(
        Regex::new(r"--network[ =]none").unwrap().is_match(&text),
        "the copy/verify containers must run with --network none"
    );
}

/// s03 (req 12, AC 7, AC 8, AC 10): CHECKLIST.md is one page with tick
/// boxes in exactly four parts, has the required steps and notes, keeps the
/// `test.ps1` phrases and has no phone number.
#[test]
fn s03_checklist_present() {
    let md = read_repo(CHECKLIST);
    let lines = md.lines().count();
    let words = md.split_whitespace().count();
    assert!(lines <= 80, "{CHECKLIST}: {lines} lines, at most 80");
    assert!(words <= 800, "{CHECKLIST}: {words} words, at most 800");
    let ticks = md.lines().filter(|l| l.contains("- [ ]")).count();
    assert!(
        ticks >= 10,
        "{CHECKLIST}: {ticks} `- [ ]` tick boxes, at least 10"
    );

    let h2: Vec<&str> = md.lines().filter(|l| l.starts_with("## ")).collect();
    assert_eq!(
        h2,
        vec!["## Before", "## During", "## After", "## Who to call"],
        "{CHECKLIST} must have exactly these four ## parts, in order"
    );

    for p in [
        "G7 PASS",
        "G8 go",
        "G-PC",
        "Run as administrator",
        "codex login",
        "Claude Code CLI",
        "ai-cli-home",
        "Backup and restore test",
        "IMPORT.md",
        "row 107",
        "toolaah-pkgtest-",
        "Other software undisturbed",
        "Cut over",
        "DRAFT",
        "Valmiki",
        "going live from day one",
    ] {
        assert!(md.contains(p), "{CHECKLIST} must contain {p:?}");
    }

    let before = flat(&section(&md, "## Before").unwrap());
    for p in [
        "gates.md",
        "build-images.sh",
        "init-site.sh",
        "migrate.sh",
        "codex login",
        "ai-cli-home",
        "IMPORT.md",
        "read-only",
        "row 107",
        "FAIL row",
        "Backup and restore test",
        "Dipen",
    ] {
        assert!(
            before.contains(p),
            "{CHECKLIST} `## Before` must mention {p:?}"
        );
    }
    let tick_before = section(&md, "## Before")
        .unwrap()
        .lines()
        .filter(|l| l.contains("- [ ]"))
        .any(|l| l.contains("read-only") || l.contains("IMPORT.md"));
    assert!(
        tick_before,
        "the read-only sheet export must be a `- [ ]` step under ## Before"
    );

    let during = flat(&section(&md, "## During").unwrap());
    for p in [
        "start.sh",
        "status.sh",
        "readyz: 200",
        "Cut over",
        "FR-66",
        "ROLLBACK.md",
    ] {
        assert!(
            during.contains(p),
            "{CHECKLIST} `## During` must mention {p:?}"
        );
    }
    let lower = during.to_lowercase();
    assert!(
        lower.contains("import") && lower.contains("reconcil"),
        "{CHECKLIST} `## During` must have the import and reconcile step"
    );

    let after = flat(&section(&md, "## After").unwrap());
    for p in [
        "toolaah-pkgtest-",
        "toolaah-swback-test",
        "toolaah-pclife-test",
        "Other software undisturbed",
    ] {
        assert!(
            after.contains(p),
            "{CHECKLIST} `## After` must mention {p:?}"
        );
    }
    assert!(
        after.to_lowercase().contains("backup"),
        "{CHECKLIST} `## After` must have the first backup step"
    );

    let all = flat(&md);
    let wa = Regex::new(r"(?i)WhatsApp[^.]{0,160}\bOFF\b[^.]{0,160}\b(until|unless)\b").unwrap();
    assert!(
        wa.is_match(&all),
        "{CHECKLIST} must say WhatsApp sends stay OFF until explicitly turned on"
    );
    assert!(
        all.contains("outbound_enabled = false")
            && all.contains("outbound_gate")
            && all.contains("CLOSED"),
        "{CHECKLIST} must name `outbound_enabled = false` and `outbound_gate` CLOSED"
    );
    assert!(
        Regex::new(r"(?i)(no|not a|without)[^.]{0,40}(shadow|parallel)")
            .unwrap()
            .is_match(&all),
        "{CHECKLIST} must say there is no shadow or parallel-trial period"
    );
    assert!(
        all.contains("sudo"),
        "{CHECKLIST} must have the sudo / Run as administrator note"
    );

    let phone = Regex::new(r"[0-9]{10}").unwrap();
    assert!(
        !phone.is_match(&md),
        "{CHECKLIST} must hold no phone number"
    );
    let who = section(&md, "## Who to call").unwrap();
    let digits_spaced = Regex::new(r"\+?\d[\d \-]{8,}\d").unwrap();
    assert!(
        !digits_spaced.is_match(&who),
        "`## Who to call` must hold no phone number, even with spaces"
    );
    let wl = who.to_lowercase();
    assert!(
        wl.contains("placeholder")
            || wl.contains("valmiki")
            || wl.contains("tbd")
            || wl.contains("to be filled"),
        "`## Who to call` must stay a placeholder for Valmiki"
    );
}

/// s04 (req 11, AC 9, AC 10): ROLLBACK.md has the PC-only numbered steps
/// in order, the rules, the Windows-package section and the test.ps1 phrases.
#[test]
fn s04_rollback_doc_steps() {
    let md = read_repo(ROLLBACK);
    for p in [
        "FR-66",
        "row 107",
        "FAIL row",
        "uninstall.ps1",
        "read-only",
        "--purge-data",
        "Valmiki",
    ] {
        assert!(md.contains(p), "{ROLLBACK} must contain {p:?}");
    }
    let sec = section(&md, "Going back to the sheets (PC-only)").unwrap_or_else(|| {
        panic!("{ROLLBACK} must have a heading `Going back to the sheets (PC-only)`")
    });

    // Split the section into numbered steps (a step runs to the next number).
    let num = Regex::new(r"^\s*(\d+)\.\s").unwrap();
    let mut steps: Vec<String> = Vec::new();
    for l in sec.lines() {
        if num.is_match(l) {
            steps.push(l.to_string());
        } else if let Some(last) = steps.last_mut() {
            last.push(' ');
            last.push_str(l);
        }
    }
    let steps: Vec<String> = steps.iter().map(|s| flat(s)).collect();
    assert!(
        steps.len() >= 9,
        "the PC-only section must have at least 9 numbered steps, found {}",
        steps.len()
    );
    let find = |what: &str, f: &dyn Fn(&str) -> bool| -> usize {
        steps
            .iter()
            .position(|s| f(s))
            .unwrap_or_else(|| panic!("no numbered step for: {what}\nsteps:\n{}", steps.join("\n")))
    };
    let decide = find("when to decide, Dipen decides", &|s| s.contains("Dipen"));
    let stop = find("tell the team to stop entering in toolaah", &|s| {
        let l = s.to_lowercase();
        l.contains("team") && l.contains("stop")
    });
    let run = find("run sudo bash ops/pc-deploy/switch-back.sh", &|s| {
        s.contains("sudo bash ops/pc-deploy/switch-back.sh")
    });
    let fail = find("a refusal or `step ... failed` means stop and call", &|s| {
        s.contains("failed") && s.to_lowercase().contains("call")
    });
    let arch = find("where the archive volume is; nothing deleted", &|s| {
        let l = s.to_lowercase();
        l.contains("archive") && l.contains("volume") && l.contains("nothing deleted")
    });
    let fr66 = find("switch the bot sheet writers back on (FR-66)", &|s| {
        s.contains("FR-66")
    });
    let book = find("confirm one new booking reaches the sheet", &|s| {
        let l = s.to_lowercase();
        l.contains("booking") && l.contains("sheet")
    });
    let gates = find("write time, reason and archive name in gates.md", &|s| {
        s.contains("gates.md")
    });
    let tell = find("who to tell: Who to call in CHECKLIST.md", &|s| {
        s.contains("CHECKLIST.md") && s.contains("Who to call")
    });
    let order = [decide, stop, run, fail, arch, fr66, book, gates, tell];
    assert!(
        order.windows(2).all(|w| w[0] < w[1]),
        "the PC-only steps must come in the spec order (decide, stop entering, run, failure, archive, FR-66, booking, gates.md, who to tell); step indexes {order:?}"
    );

    let all = flat(&md);
    assert!(
        Regex::new(r"(?i)switch-back\.sh[^.]{0,120}(sends no|does not send|never sends|no)[^.]{0,40}WhatsApp")
            .unwrap()
            .is_match(&all),
        "{ROLLBACK} must say switch-back.sh sends no WhatsApp message"
    );
    let win = md
        .lines()
        .find(|l| l.starts_with('#') && (l.contains("U4.01") || l.contains("Windows")))
        .unwrap_or_else(|| {
            panic!("{ROLLBACK} must keep a headed Windows-service package (U4.01) section")
        });
    let wsec = flat(&section(&md, win.trim_start_matches('#').trim()).unwrap());
    assert!(
        wsec.contains("uninstall.ps1") && wsec.contains("--purge-data"),
        "the Windows-service section must name uninstall.ps1 and the never --purge-data rule"
    );
    assert!(
        Regex::new(r"(?i)(never|not|no)[^.]{0,60}--purge-data")
            .unwrap()
            .is_match(&wsec),
        "the Windows-service section must say never --purge-data"
    );
    let later = section(&md, "Coming back to toolaah later")
        .unwrap_or_else(|| panic!("{ROLLBACK} must keep `Coming back to toolaah later`"));
    assert!(
        later.contains("start.sh"),
        "`Coming back to toolaah later` must point at start.sh for PC-only"
    );
    assert!(
        Regex::new(r"(?i)(never|nothing)[^.]{0,80}(row 107|FAIL row)")
            .unwrap()
            .is_match(&all)
            || Regex::new(r"(?i)(row 107|FAIL row)[^.]{0,80}(never|untouched|not touched)")
                .unwrap()
                .is_match(&all),
        "{ROLLBACK} must keep the rule that nothing touches row 107 or any FAIL row"
    );
}

/// s05 (req 9 static, req 10, AC 4, AC 6): the self-test script and the
/// tracked evidence logs and README.
#[test]
fn s05_self_test_and_evidence() {
    let t = read_repo(SELF_TEST);
    for p in [
        "toolaah-swback-test",
        "toolaah-swback-test-sheet",
        "mktemp -d",
        "test-lifecycle/compose.yaml",
        "start.sh",
        "--pin",
        "switch-back.sh",
        "test: all cases passed",
        "trap",
        "--network none",
    ] {
        assert!(t.contains(p), "{SELF_TEST} must contain {p:?}");
    }
    for c in CASES {
        assert!(t.contains(c), "{SELF_TEST} must have case {c}");
    }
    let banned = Regex::new(
        r"\b55432\b|:5432\b|\b5432:|\b8080:|toolaah-test\b|toolaah-rsc-pg|rakazo|bullion|\bprune\b|\bports:|(^|\s)(-p|--publish)\s+\S*:",
    )
    .unwrap();
    let hits: Vec<String> = code_lines(&t)
        .into_iter()
        .filter(|(_, l)| banned.is_match(l))
        .map(|(n, l)| format!("{SELF_TEST}:{n}: {l}"))
        .collect();
    assert!(
        hits.is_empty(),
        "the self-test must publish no port, use no protected name and never prune:\n{}",
        hits.join("\n")
    );

    let tracked = git(&["ls-files", EVIDENCE]);
    for f in ["test.log", "test-wsl2.log", "README.md"] {
        let p = format!("{EVIDENCE}/{f}");
        assert!(
            tracked.lines().any(|l| l == p),
            "{p} must be committed (git ls-files)"
        );
    }
    let fail = Regex::new(r"\bFAIL\b").unwrap();
    let secret = Regex::new(r"(?i)password\s*[=:]\s*\S").unwrap();
    for f in ["test.log", "test-wsl2.log"] {
        let log = read_repo(&format!("{EVIDENCE}/{f}"));
        let last = log
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        assert_eq!(
            last.trim(),
            "test: all cases passed",
            "{EVIDENCE}/{f} last line"
        );
        for c in CASES {
            assert!(
                log.lines().any(|l| l.contains("PASS") && l.contains(c)),
                "{EVIDENCE}/{f} must have a PASS line for {c}"
            );
        }
        let fails: Vec<&str> = log.lines().filter(|l| fail.is_match(l)).collect();
        assert!(fails.is_empty(), "{EVIDENCE}/{f} has FAIL lines: {fails:?}");
        assert!(
            !secret.is_match(&log),
            "{EVIDENCE}/{f} must hold no secret value"
        );
    }
    let readme = read_repo(&format!("{EVIDENCE}/README.md"));
    assert!(
        readme.contains("bash ops/pc-deploy/test-switch-back.sh") && readme.contains("wsl.exe"),
        "{EVIDENCE}/README.md must name the Linux and the wsl.exe commands"
    );
    for c in CASES {
        assert!(
            readme.contains(c),
            "{EVIDENCE}/README.md must name case {c}"
        );
    }
    let rl = readme.to_lowercase();
    assert!(
        rl.contains("before")
            && rl.contains("after")
            && rl.contains("network")
            && rl.contains("volume"),
        "{EVIDENCE}/README.md must give before/after counts of containers, networks and volumes"
    );
}

/// s06 (req 13, AC 9, AC 10, AC 11): the historical CR-206e change
/// (`HIST_BASE..HIST_END`, the two parents of the PR #1003 merge; CR-213)
/// is only the six allowed paths (plus this holdout directory, committed by
/// the product-tests lane); both docs are modified in place; no new
/// rollback/checklist doc; nothing under ops/package. Then the current
/// tree: the three files still exist, and no tracked or untracked second
/// rollback/checklist doc or golive path exists. Unrelated files on the
/// current branch are not flagged.
#[test]
fn s06_diff_scope() {
    require_commit(HIST_BASE);
    require_commit(HIST_END);
    let (b, e) = (HIST_BASE, HIST_END);
    let ns = git(&["diff", "--name-status", b, e]);
    let mut seen = BTreeSet::new();
    let mut bad = Vec::new();
    for l in ns.lines() {
        let mut parts = l.split('\t');
        let status = parts.next().unwrap_or("");
        let paths: Vec<&str> = parts.collect();
        let path = *paths.last().unwrap_or(&"");
        seen.insert(path.to_string());
        let allowed = matches!(
            path,
            "ops/pc-deploy/switch-back.sh"
                | "ops/pc-deploy/test-switch-back.sh"
                | "packaging/ROLLBACK.md"
                | "packaging/CHECKLIST.md"
        ) || path.starts_with("evidence/CR-206e/")
            // The product-tests lane (job holdout) committed this directory
            // on the same branch; only these test files are allowed, nothing
            // else under tests/.
            || path.starts_with("tests/e2e/cr_206e_switch_back/");
        if !allowed {
            bad.push(l.to_string());
        }
        if path == ROLLBACK || path == CHECKLIST {
            assert_eq!(status, "M", "{path} must be modified in place, got {l:?}");
        }
        let low = path.to_lowercase();
        if (low.contains("rollback") || low.contains("checklist"))
            && path != ROLLBACK
            && path != CHECKLIST
            && path.ends_with(".md")
        {
            bad.push(format!("{l} (a second rollback/checklist doc)"));
        }
        if path.starts_with("ops/golive/") || path.starts_with("docs/golive/") {
            bad.push(format!("{l} (golive path)"));
        }
    }
    assert!(
        bad.is_empty(),
        "files outside the CR-206e scope in {b}..{e}:\n{}",
        bad.join("\n")
    );
    for want in [SCRIPT, SELF_TEST, ROLLBACK, CHECKLIST] {
        assert!(
            seen.contains(want),
            "{want} must be in the CR-206e diff {b}..{e}"
        );
    }
    for f in ["test.log", "test-wsl2.log", "README.md"] {
        let p = format!("{EVIDENCE}/{f}");
        assert!(
            seen.contains(&p),
            "{p} must be in the CR-206e diff {b}..{e}"
        );
    }
    let pkg = git(&["diff", "--name-only", b, e, "--", "ops/package"]);
    assert!(
        pkg.trim().is_empty(),
        "ops/package must be unchanged by CR-206e ({b}..{e}):\n{pkg}"
    );

    // Current tree: the three files still exist.
    let root = repo_root();
    for want in [ROLLBACK, CHECKLIST, SCRIPT] {
        assert!(
            root.join(want).is_file(),
            "{want} must exist in the current tree"
        );
    }

    // Current tree, tracked and untracked: no second rollback/checklist
    // doc (any file under packaging/ or docs/ so named) and nothing under ops/golive/
    // or docs/golive/. Other files are not this test's business.
    let tracked = git(&["ls-files"]);
    let untracked = git(&["ls-files", "--others", "--exclude-standard"]);
    let mut cur_bad = Vec::new();
    for (kind, list) in [("tracked", &tracked), ("untracked", &untracked)] {
        for path in list.lines() {
            let path = path.replace('\\', "/");
            let low = path.to_lowercase();
            let doc_dir = low.starts_with("packaging/") || low.starts_with("docs/");
            if doc_dir
                && (low.contains("rollback") || low.contains("checklist"))
                && path != ROLLBACK
                && path != CHECKLIST
            {
                cur_bad.push(format!("{kind}: {path} (a second rollback/checklist doc)"));
            }
            if low.starts_with("ops/golive/") || low.starts_with("docs/golive/") {
                cur_bad.push(format!("{kind}: {path} (golive path)"));
            }
        }
    }
    assert!(
        cur_bad.is_empty(),
        "current tree breaks the CR-206e scope:\n{}",
        cur_bad.join("\n")
    );
}

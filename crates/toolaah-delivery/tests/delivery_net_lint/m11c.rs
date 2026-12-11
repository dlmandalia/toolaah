//! m11c (txn §2): every `UPDATE ask SET state = 'EXPIRED'` in production source (`crates/*/src/**/*.rs`
//! and `contracts/sql/**/*.sql`) carries `kind NOT IN ('carry_settle','net_fix')`, or is the txn §3
//! step 9 credit expire under `crates/toolaah-delivery/src/delivery_net/`. Statements that break the
//! rule today are pinned in `PINNED`, which can only shrink.

use std::fs;
use std::path::{Path, PathBuf};

use crate::lint::manifest_dir;

/// Pre-existing expiry statements without the guard, as (path, normalised statement).
const PINNED: &[(&str, &str)] = &[
    // pre-existing; CR-063 adds the guard
    (
        "crates/toolaah-delivery/src/carry_settle_ask/hook.rs",
        "update ask set state='expired',version=version+1,updated_at=now()where kind='carry_settle' and payload->>'trade_id'=$1 and state='open'",
    ),
    // pre-existing; CR-063 adds the guard
    (
        "crates/toolaah-notes/src/store.rs",
        "update ask set state='expired' where id=$1 and state='open'",
    ),
    // pre-existing; CR-063 adds the guard
    (
        "crates/toolaah-outbox/src/booking_post/txn/ack_post.rs",
        "update ask set state='expired',version=version+1,updated_at=clock_timestamp()where claim_key=$1 and state='open'",
    ),
    // pre-existing; CR-063 adds the guard
    (
        "crates/toolaah-outbox/src/booking_post/txn/ask_answer.rs",
        "update ask set state='expired',version=version+1,updated_at=clock_timestamp()where claim_key=$1 and state='open'",
    ),
];

const GUARD: &str = "kind not in('carry_settle','net_fix')";
const STEP9_DIR: &str = "crates/toolaah-delivery/src/delivery_net/";

/// Lowercase, whitespace collapsed, and no space next to `= , ( ) < > - + : ;`.
pub fn norm(text: &str) -> String {
    let single = text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let tight = |c: char| "=,()<>-+:;".contains(c);
    let chars: Vec<char> = single.chars().collect();
    let mut out = String::with_capacity(single.len());
    for (i, c) in chars.iter().enumerate() {
        let drop = *c == ' '
            && (i > 0 && tight(chars[i - 1]) || chars.get(i + 1).is_some_and(|n| tight(*n)));
        if !drop {
            out.push(*c);
        }
    }
    out
}

/// Comment lines dropped (`//` in Rust, `--` in SQL) and Rust `\` string continuations joined.
fn code_text(text: &str, sql: bool) -> String {
    let comment = if sql { "--" } else { "//" };
    let kept: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim_start().starts_with(comment))
        .collect();
    let mut out = String::new();
    let mut join = false;
    for line in kept {
        let line = if join { line.trim_start() } else { line };
        if !sql && line.ends_with('\\') {
            out.push_str(&line[..line.len() - 1]);
            join = true;
        } else {
            out.push_str(line);
            out.push('\n');
            join = false;
        }
    }
    out
}

/// Every normalised `UPDATE ask SET .. state='expired' ..` statement in `text`. A statement ends at
/// the closing quote of its Rust literal or at `;`.
pub fn expiry_statements(text: &str, sql: bool) -> Vec<String> {
    let code = norm(&code_text(text, sql));
    let mut out = Vec::new();
    for (i, _) in code.match_indices("update ask set ") {
        if code[..i]
            .chars()
            .next_back()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            continue;
        }
        let rest = &code[i..];
        let end = rest.find(['"', ';']).unwrap_or(rest.len());
        let stmt = rest[..end].trim();
        let set = stmt.split(" where ").next().unwrap_or(stmt);
        let set = set.split(")where ").next().unwrap_or(set);
        if set.contains("state='expired'") {
            out.push(stmt.to_owned());
        }
    }
    out
}

/// The txn §3 step 9 credit expire: SET starts with `state='expired'` and the WHERE is exactly
/// `kind='carry_settle' and payload->>'net_id'=$<name>::text and state='open'`.
pub fn is_step9(stmt: &str) -> bool {
    let Some(rest) = stmt.strip_prefix("update ask set state='expired'") else {
        return false;
    };
    let Some(at) = rest.rfind("where ") else {
        return false;
    };
    let Some(after) =
        rest[at + "where ".len()..].strip_prefix("kind='carry_settle' and payload->>'net_id'=$")
    else {
        return false;
    };
    let name = after
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .count();
    name > 0 && &after[name..] == "::text and state='open'"
}

/// True when `stmt` at `path` meets m11c without the pinned list.
pub fn passes(path: &str, stmt: &str) -> bool {
    stmt.contains(GUARD) || (path.starts_with(STEP9_DIR) && is_step9(stmt))
}

/// m11c findings for in-memory files `(path, text)` against `pinned`: statements that neither pass
/// nor are pinned, and pinned entries that match nothing.
pub fn check_sources(files: &[(String, String)], pinned: &[(&str, &str)]) -> Vec<String> {
    let mut out = Vec::new();
    let mut used = vec![false; pinned.len()];
    for (path, text) in files {
        for stmt in expiry_statements(text, path.ends_with(".sql")) {
            if passes(path, &stmt) {
                continue;
            }
            match pinned.iter().position(|(p, s)| p == path && *s == stmt) {
                Some(k) => used[k] = true,
                None => out.push(format!(
                    "m11c: {path}: expiry without kind NOT IN ('carry_settle','net_fix'): {stmt}"
                )),
            }
        }
    }
    for ((path, stmt), used) in pinned.iter().zip(used) {
        if !used {
            out.push(format!(
                "m11c: pinned entry no longer in source, drop it from PINNED: {path}: {stmt}"
            ));
        }
    }
    out
}

fn walk(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk(&path, ext, out);
        } else if path.extension().is_some_and(|e| e == ext) {
            out.push(path);
        }
    }
}

/// Every production source file as (repo-relative path with `/`, text), sorted.
fn production_sources() -> Vec<(String, String)> {
    let root = manifest_dir().join("../..");
    let mut paths = Vec::new();
    for krate in fs::read_dir(root.join("crates")).unwrap() {
        walk(&krate.unwrap().path().join("src"), "rs", &mut paths);
    }
    walk(&root.join("contracts/sql"), "sql", &mut paths);
    let mut out: Vec<(String, String)> = paths
        .into_iter()
        .map(|p| {
            let rel = p
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            (rel, fs::read_to_string(&p).unwrap())
        })
        .collect();
    out.sort();
    out
}

#[test]
fn delivery_net_lint_m11c_source_scan() {
    let files = production_sources();
    assert!(
        files.iter().any(|(p, _)| p.starts_with(STEP9_DIR)),
        "scan root"
    );
    let found = check_sources(&files, PINNED);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn delivery_net_lint_m11c_checker() {
    let file = |p: &str, t: &str| vec![(p.to_owned(), t.to_owned())];
    let bare = "const X: &str = \"UPDATE ask SET state='EXPIRED' WHERE id=$1\";";
    let found = check_sources(&file("crates/x/src/a.rs", bare), &[]);
    assert_eq!(found.len(), 1);
    assert!(
        found[0].starts_with("m11c: crates/x/src/a.rs: "),
        "{}",
        found[0]
    );
    let guarded = "const X: &str = \"UPDATE ask SET state = 'EXPIRED' WHERE id = $1 \\\n    AND kind NOT IN ( 'carry_settle', 'net_fix' )\";";
    assert!(check_sources(&file("crates/x/src/a.rs", guarded), &[]).is_empty());
    let step9 = "const E: &str = \"UPDATE ask SET state = 'EXPIRED' WHERE kind = 'carry_settle' AND payload->>'net_id' = $n::text AND state = 'OPEN'\";";
    assert!(
        check_sources(
            &file("crates/toolaah-delivery/src/delivery_net/sql.rs", step9),
            &[]
        )
        .is_empty()
    );
    assert_eq!(
        check_sources(&file("crates/toolaah-notes/src/a.rs", step9), &[]).len(),
        1
    );
    // Comment lines are skipped; other ask updates are not expiry statements.
    let other = "// UPDATE ask SET state = 'EXPIRED' WHERE id = $1\nconst A: &str = \"UPDATE ask SET state = 'ANSWERED' WHERE id = $1\";";
    assert!(check_sources(&file("crates/x/src/a.rs", other), &[]).is_empty());
    // SQL source ends a statement at `;`.
    let sql = "UPDATE ask SET state = 'EXPIRED' WHERE id = 1;\nSELECT 1;";
    assert_eq!(
        expiry_statements(sql, true),
        ["update ask set state='expired' where id=1"]
    );
}

#[test]
fn delivery_net_lint_m11c_pinned_list_only_shrinks() {
    let stmt = "update ask set state='expired' where id=$1 and state='open'";
    let pinned = [("crates/x/src/a.rs", stmt)];
    let source =
        "const X: &str = \"UPDATE ask SET state = 'EXPIRED' WHERE id = $1 AND state = 'OPEN'\";";
    assert!(
        check_sources(
            &[("crates/x/src/a.rs".to_owned(), source.to_owned())],
            &pinned
        )
        .is_empty()
    );
    // Once the guard lands (CR-063) the entry matches nothing and must be dropped.
    let found = check_sources(&[("crates/x/src/a.rs".to_owned(), String::new())], &pinned);
    assert_eq!(found.len(), 1);
    assert!(
        found[0].contains("pinned entry no longer in source"),
        "{}",
        found[0]
    );
}

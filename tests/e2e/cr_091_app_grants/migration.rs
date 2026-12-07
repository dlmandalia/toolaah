//! Finds and parses the CR-091 grants migration in `contracts/sql/`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The three tables CR-091 grants on.
pub const TABLES: [&str; 3] = ["do_number", "note_number", "settlement"];

/// Last migration on origin/main before CR-091 (CR-086).
pub const LAST_BEFORE: u32 = 222;
/// Held for CR-087; CR-091 must not take it.
pub const RESERVED: u32 = 223;

pub fn sql_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/sql")
}

/// Every `contracts/sql/*.sql` file, sorted by file name (apply order).
pub fn all_files() -> Vec<PathBuf> {
    let dir = sql_dir();
    let mut v: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "sql"))
        .collect();
    v.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    v
}

pub fn name(p: &Path) -> String {
    p.file_name().unwrap().to_string_lossy().into_owned()
}

pub fn number(p: &Path) -> Option<u32> {
    let n = name(p);
    n.get(..4).and_then(|d| d.parse().ok())
}

/// Removes `--` line comments and `/* */` block comments (no nesting; the
/// grant files use neither inside string literals).
pub fn strip_comments(sql: &str) -> String {
    let mut out = String::with_capacity(sql.len());
    let mut rest = sql;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("--") {
            rest = r.find('\n').map_or("", |i| &r[i..]);
        } else if let Some(r) = rest.strip_prefix("/*") {
            rest = r.find("*/").map_or("", |i| &r[i + 2..]);
        } else {
            let c = rest.chars().next().unwrap();
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// Comment text only (`--` lines), lowercased.
pub fn comment_text(sql: &str) -> String {
    sql.lines()
        .filter_map(|l| l.trim_start().strip_prefix("--"))
        .collect::<Vec<_>>()
        .join("\n")
        .to_lowercase()
}

/// Non-comment statements, whitespace collapsed, lowercased, no `;`.
pub fn statements(sql: &str) -> Vec<String> {
    strip_comments(sql)
        .split(';')
        .map(|s| {
            s.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        })
        .filter(|s| !s.is_empty())
        .collect()
}

fn grants_on_cr091_table(sql: &str) -> bool {
    statements(sql).iter().any(|s| {
        s.starts_with("grant ")
            && TABLES.iter().any(|t| {
                s.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .any(|w| w == *t)
            })
    })
}

/// Candidate CR-091 files: numbered after 0222, granting on a CR-091 table.
pub fn candidates() -> Vec<PathBuf> {
    all_files()
        .into_iter()
        .filter(|p| number(p).is_some_and(|n| n > LAST_BEFORE))
        .filter(|p| grants_on_cr091_table(&std::fs::read_to_string(p).unwrap()))
        .collect()
}

/// The CR-091 migration. Panics unless exactly one candidate exists.
pub fn find() -> PathBuf {
    let c = candidates();
    assert_eq!(
        c.len(),
        1,
        "expected exactly one migration after 0222 granting on do_number / note_number / \
         settlement to toolaah_app, found {:?}",
        c.iter().map(|p| name(p)).collect::<Vec<_>>()
    );
    c.into_iter().next().unwrap()
}

/// One privilege: (privilege, column or "" for table level, table, grantee).
pub type Priv = (String, String, String, String);

/// Parses one `grant <privs> on [table] <rels> to <roles>` statement into
/// its privileges. Panics on anything else, including `with grant option`.
pub fn parse_grant(stmt: &str) -> Vec<Priv> {
    let s = stmt.trim();
    let body = s
        .strip_prefix("grant ")
        .unwrap_or_else(|| panic!("not a GRANT statement: {s}"));
    assert!(
        !body.contains("with grant option"),
        "WITH GRANT OPTION is not allowed: {s}"
    );
    let on = body
        .find(" on ")
        .unwrap_or_else(|| panic!("GRANT without ON (role grant?): {s}"));
    let privs = &body[..on];
    let after_on = &body[on + 4..];
    let to = after_on
        .find(" to ")
        .unwrap_or_else(|| panic!("GRANT without TO: {s}"));
    let mut rels = after_on[..to].trim();
    let roles = after_on[to + 4..].trim();
    if let Some(r) = rels.strip_prefix("table ") {
        rels = r.trim();
    }
    assert!(
        !rels.starts_with("all ") && !rels.starts_with("sequence") && !rels.starts_with("schema"),
        "unexpected GRANT target `{rels}`: {s}"
    );
    let rels: Vec<String> = rels
        .split(',')
        .map(|r| {
            r.trim()
                .trim_start_matches("public.")
                .trim_matches('"')
                .to_string()
        })
        .collect();
    let roles: Vec<String> = roles
        .split(',')
        .map(|r| r.trim().trim_matches('"').to_string())
        .collect();

    // Split privileges on commas outside parentheses.
    let mut items = Vec::new();
    let (mut depth, mut cur) = (0i32, String::new());
    for ch in privs.chars() {
        match ch {
            '(' => {
                depth += 1;
                cur.push(ch);
            }
            ')' => {
                depth -= 1;
                cur.push(ch);
            }
            ',' if depth == 0 => items.push(std::mem::take(&mut cur)),
            _ => cur.push(ch),
        }
    }
    items.push(cur);

    let mut out = Vec::new();
    for it in items {
        let it = it.trim();
        let (p, cols): (String, Vec<String>) = match it.find('(') {
            Some(i) => {
                let p = it[..i].trim().to_string();
                let inner = it[i + 1..].trim_end_matches(')');
                (
                    p,
                    inner
                        .split(',')
                        .map(|c| c.trim().trim_matches('"').to_string())
                        .collect(),
                )
            }
            None => (it.to_string(), vec![String::new()]),
        };
        let p = if p == "all privileges" {
            "all".into()
        } else {
            p
        };
        for rel in &rels {
            for role in &roles {
                for c in &cols {
                    out.push((p.clone(), c.clone(), rel.clone(), role.clone()));
                }
            }
        }
    }
    out
}

/// Exactly the privileges spec requirement 2 / AC2 allow.
pub fn expected() -> BTreeSet<Priv> {
    let mut s = BTreeSet::new();
    let app = "toolaah_app".to_string();
    for t in TABLES {
        s.insert(("select".into(), String::new(), t.into(), app.clone()));
        s.insert(("insert".into(), String::new(), t.into(), app.clone()));
    }
    s.insert((
        "update".into(),
        "state".into(),
        "do_number".into(),
        app.clone(),
    ));
    s.insert((
        "update".into(),
        "state".into(),
        "note_number".into(),
        app.clone(),
    ));
    s.insert(("update".into(), "id".into(), "settlement".into(), app));
    s
}

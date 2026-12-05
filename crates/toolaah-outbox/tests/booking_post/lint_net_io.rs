//! No-net-IO / L13 lint (04-lld/08-delta-v042-txn.md §1 "No-net-IO (L13)"): no txn file names a
//! network client or the sender, and no file of `src/booking_post/**` or `src/handoff/booking_post/**`
//! outside `txn/*.rs` names `Transaction`. Comments are ignored; code and string literals count.

use std::fs;
use std::path::{Path, PathBuf};

use super::manifest_dir;

/// Names a txn file must not contain.
pub const DENY: [&str; 6] = [
    "reqwest",
    "hyper",
    "tokio::net",
    "std::net",
    "GatedRow::deliver",
    "bridge",
];

/// `src` without `//` and `/* */` comments; string and char literals are kept as they are.
pub fn strip_comments(src: &str) -> String {
    let c: Vec<char> = src.chars().collect();
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < c.len() {
        match (c[i], at(i + 1)) {
            ('/', '/') => {
                while i < c.len() && c[i] != '\n' {
                    i += 1;
                }
            }
            ('/', '*') => {
                let mut depth = 0;
                while i < c.len() {
                    if c[i] == '/' && at(i + 1) == '*' {
                        depth += 1;
                        i += 2;
                    } else if c[i] == '*' && at(i + 1) == '/' {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            }
            ('"', _) => {
                out.push('"');
                i += 1;
                while i < c.len() && c[i] != '"' {
                    if c[i] == '\\' {
                        out.push(c[i]);
                        i += 1;
                    }
                    if let Some(&ch) = c.get(i) {
                        out.push(ch);
                    }
                    i += 1;
                }
                out.push('"');
                i += 1;
            }
            (ch, _) => {
                out.push(ch);
                i += 1;
            }
        }
    }
    out
}

fn has_word(text: &str, word: &str) -> bool {
    let ident = |ch: char| ch.is_alphanumeric() || ch == '_';
    text.match_indices(word).any(|(p, _)| {
        let before = text[..p].chars().next_back().is_none_or(|ch| !ident(ch));
        let after = text[p + word.len()..]
            .chars()
            .next()
            .is_none_or(|ch| !ident(ch));
        before && after
    })
}

/// Violations of one file; `rel` is its path from the crate root with `/` separators.
pub fn violations(rel: &str, src: &str) -> Vec<String> {
    let code = strip_comments(src);
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let in_txn = rel.starts_with("src/booking_post/txn/");
    let in_scope =
        rel.starts_with("src/booking_post/") || rel.starts_with("src/handoff/booking_post/");
    let mut out = Vec::new();
    if in_txn {
        for name in DENY {
            let hit = if name == "bridge" {
                code.to_ascii_lowercase().contains(name)
            } else {
                code.contains(name) || compact.contains(name)
            };
            if hit {
                out.push(format!("{rel}: names {name} (L13 no network IO in a txn)"));
            }
        }
    }
    if in_scope && !in_txn && has_word(&code, "Transaction") {
        out.push(format!("{rel}: names Transaction outside txn/*.rs (L13)"));
    }
    out
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Every `.rs` under `src/booking_post/` and `src/handoff/booking_post/`, crate-relative.
fn scope() -> Vec<(String, PathBuf)> {
    let root = manifest_dir();
    let mut files = Vec::new();
    rs_files(&root.join("src/booking_post"), &mut files);
    rs_files(&root.join("src/handoff/booking_post"), &mut files);
    files.sort();
    files
        .into_iter()
        .map(|p| {
            let rel = p
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            (rel, p)
        })
        .collect()
}

#[test]
fn booking_post_net_io_lint_passes_on_real_tree() {
    let files = scope();
    assert!(
        files
            .iter()
            .any(|(r, _)| r == "src/booking_post/txn/ack_post.rs"),
        "{files:?}"
    );
    assert!(
        files
            .iter()
            .any(|(r, _)| r == "src/handoff/booking_post/mod.rs"),
        "{files:?}"
    );
    let mut bad = Vec::new();
    for (rel, path) in &files {
        bad.extend(violations(rel, &fs::read_to_string(path).unwrap()));
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn booking_post_net_io_lint_fails_on_reqwest_fixture() {
    let src =
        fs::read_to_string(manifest_dir().join("tests/booking_post/fixtures/net_io.rs")).unwrap();
    let bad = violations("src/booking_post/txn/fixture.rs", &src);
    assert_eq!(bad.len(), 1, "{bad:?}");
    assert!(bad[0].contains("reqwest"), "{bad:?}");
}

#[test]
fn booking_post_net_io_lint_denies_each_name_and_ignores_comments() {
    for name in [
        "hyper::Client",
        "tokio::net::TcpStream",
        "std :: net :: TcpStream",
        "GatedRow::deliver(row)",
        "bridge_send()",
    ] {
        let src = format!("fn f() {{ let _ = {name}; }}");
        assert!(
            !violations("src/booking_post/txn/x.rs", &src).is_empty(),
            "{name}"
        );
    }
    let doc = "//! The bridge calls /ack; reqwest is never used here.\n/* hyper */ fn f() {}\n";
    assert!(violations("src/booking_post/txn/x.rs", doc).is_empty());
}

#[test]
fn booking_post_l13_transaction_only_in_txn_files() {
    let src = "pub async fn run(tx: &mut sqlx::Transaction<'_, Postgres>) {}\n";
    assert!(violations("src/booking_post/txn/intent.rs", src).is_empty());
    assert_eq!(violations("src/booking_post/mod.rs", src).len(), 1);
    assert_eq!(violations("src/handoff/booking_post/mod.rs", src).len(), 1);
    let doc = "//! Each txn takes `&mut Transaction`.\nfn f() {}\n";
    assert!(violations("src/booking_post/mod.rs", doc).is_empty());
}

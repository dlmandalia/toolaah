//! Std-only F8 lock-order checker (N1, N2) and workspace source scanner shared by the lint tests
//! and the handoff lock-log test (04-lld/06-delta-v032-txn.md §1; ADR-017; ADR-024 R9).
//!
//! The scanner is per file and per line: a lock clause is `from <ident>` followed later on the same
//! line by `for update` or `for share` (case-insensitive). A file's clauses form one sequence.

use std::fs;
use std::path::{Path, PathBuf};

/// F8 lock order, copied from txn §1; `party_send_switch` takes the `party` slot.
pub const F8: [&str; 26] = [
    "msg_claim",
    "booking_post",
    "trade",
    "receipt",
    "bar",
    "allocation",
    "delivery_net",
    "excess_entry",
    "doc",
    "doc_version",
    "invoice",
    "invoice_bar",
    "invoice_line",
    "invoice_bind_prompt",
    "series",
    "do_number",
    "settlement",
    "note",
    "note_number",
    "invoice_adjust",
    "ask",
    "banner",
    "outbox",
    "party",
    "setting",
    "ledger_head",
];

/// Dir names the scans skip at any depth.
const SKIP_NAMES: [&str; 3] = ["target", ".git", "node_modules"];
/// Workspace-relative dirs the scans skip.
const SKIP: [&str; 3] = [
    "factory",
    "crates/toolaah-outbox/tests/handoff/fixtures",
    "crates/toolaah-outbox/tests/handoff/ui",
];

/// One lock clause in scan or lock-log order.
#[derive(Clone, Debug)]
pub struct Lock {
    pub table: String,
    pub share: bool,
    /// For `party_send_switch` clauses: rows are taken in `party_id` order.
    pub ordered_by_party: bool,
    /// Where it came from, for messages.
    pub at: String,
}

/// F8 position of `table`, or `None` for tables outside F8.
pub fn slot(table: &str) -> Option<usize> {
    let table = if table == "party_send_switch" {
        "party"
    } else {
        table
    };
    F8.iter().position(|t| *t == table)
}

/// N1 and N2 violations in one lock sequence.
pub fn check(locks: &[Lock]) -> Vec<String> {
    let outbox = slot("outbox");
    let mut out = Vec::new();
    let mut held_outbox = false;
    let mut held_party = false;
    for lock in locks {
        let pos = slot(&lock.table);
        if held_outbox && pos.is_some() && pos < outbox {
            out.push(format!(
                "N1: {} locked after outbox at {}",
                lock.table, lock.at
            ));
        }
        if held_party && (lock.table == "trade" || lock.table == "ask") {
            out.push(format!(
                "N2: {} locked after party at {}",
                lock.table, lock.at
            ));
        }
        if lock.table == "party_send_switch" && lock.share && !lock.ordered_by_party {
            out.push(format!(
                "N2: party_send_switch for share without order by party_id at {}",
                lock.at
            ));
        }
        held_outbox |= lock.table == "outbox";
        held_party |= lock.table == "party" || lock.table == "party_send_switch";
    }
    out
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Lock clauses in `text`, line by line; `origin` labels them.
pub fn scan_text(text: &str, origin: &str) -> Vec<Lock> {
    let mut locks = Vec::new();
    for (n, line) in text.replace("\r\n", "\n").lines().enumerate() {
        let lower = line.to_ascii_lowercase();
        let mut from = 0;
        while let Some(hit) = lower[from..].find("from") {
            let start = from + hit;
            from = start + 4;
            if lower[..start].chars().next_back().is_some_and(is_ident) {
                continue;
            }
            let rest = &lower[start + 4..];
            if !rest.starts_with(char::is_whitespace) {
                continue;
            }
            let rest = rest.trim_start().trim_start_matches('"');
            let ident: String = rest.chars().take_while(|c| is_ident(*c)).collect();
            if ident.is_empty() {
                continue;
            }
            let tail = rest[ident.len()..]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let update = tail.find("for update");
            let share = tail.find("for share");
            if update.is_none() && share.is_none() {
                continue;
            }
            let share = match (update, share) {
                (Some(u), Some(s)) => s < u,
                (None, Some(_)) => true,
                _ => false,
            };
            locks.push(Lock {
                ordered_by_party: tail.contains("order by party_id"),
                table: ident,
                share,
                at: format!("{origin}:{}", n + 1),
            });
        }
    }
    locks
}

/// N1/N2 violations of one file on disk.
pub fn check_file(path: &Path, origin: &str) -> Vec<String> {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    check(&scan_text(&text, origin))
}

/// Package dir at run time: a shared CARGO_TARGET_DIR can reuse a test binary built in another
/// worktree, so the compile-time path may be gone (ADR-024 R9).
pub fn manifest_dir() -> PathBuf {
    std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}

pub fn root() -> PathBuf {
    manifest_dir().join("../..")
}

/// `path` relative to `root` with `/` separators.
pub fn rel(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Every `.rs`/`.sql` file under `root`, sorted, minus the skipped dirs.
pub fn sources(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        let entries = fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display()));
        for entry in entries {
            let path = entry.unwrap().path();
            let name = rel(root, &path);
            if path.is_dir() {
                let base = name.rsplit('/').next().unwrap_or_default();
                if !SKIP_NAMES.contains(&base) && !SKIP.contains(&name.as_str()) {
                    dirs.push(path);
                }
            } else if path.extension().is_some_and(|e| e == "rs" || e == "sql") {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// `.rs` files outside `src/handoff/` that write a `GatedRow` struct literal.
pub fn gated_row_literals(root: &Path) -> Vec<String> {
    let name = concat!("Gated", "Row");
    let mut hits = Vec::new();
    for path in sources(root) {
        let origin = rel(root, &path);
        if !origin.ends_with(".rs") || origin.starts_with("crates/toolaah-outbox/src/handoff/") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        let mut from = 0;
        while let Some(hit) = text[from..].find(name) {
            let end = from + hit + name.len();
            from = end;
            if text[end..].trim_start().starts_with('{') {
                hits.push(origin.clone());
                break;
            }
        }
    }
    hits
}

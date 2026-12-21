//! The std-only checker: the lock order from `lock_order.txt`, the statement classifier, the
//! source walk of `lock_trades` / `save` and the `(table, key)` order rule.
//!
//! Statements: `SELECT .. FROM <t> .. FOR UPDATE | FOR NO KEY UPDATE | FOR SHARE | FOR KEY SHARE`
//! locks `<t>` (the table after the first `FROM`), `INSERT INTO <t>`, `UPDATE <t>` and `DELETE
//! FROM <t>` write `<t>`, and a plain `SELECT` takes no lock and is skipped.
//!
//! Rules: `order` (ranks never go down along the sequence), `unknown` (a locked or written table
//! is not in `lock_order.txt`), `sequence` (the folded sequence is exactly `trade` FOR SHARE then
//! `allocation` INSERT), `sort-trade` (`sort_unstable()` before the trade lock in `lock_trades`)
//! and `sort-bar` (`sort_unstable_by_key(|r| r.bar_id)` before the insert in `save`).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

/// The source under test, read at build time (`src/**` is read-only for this target).
pub const COMMIT_RS: &str = include_str!("../../src/pg/commit.rs");

/// The trade sort `lock_trades` must run before its first trade lock.
pub const TRADE_SORT: &str = "sort_unstable()";
/// The bar sort `save` must run before its first allocation insert.
pub const BAR_SORT: &str = "sort_unstable_by_key(|r| r.bar_id)";

/// Lock or write mode of one statement.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    ForUpdate,
    ForNoKeyUpdate,
    ForShare,
    ForKeyShare,
    Insert,
    Update,
    Delete,
}

/// One locking step of the source walk: the const it came from, its table and mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub konst: String,
    pub table: String,
    pub mode: Mode,
}

/// One rule violation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub rule: &'static str,
    pub msg: String,
}

pub fn manifest_dir() -> PathBuf {
    // Runtime path: a shared CARGO_TARGET_DIR can reuse a test binary built in another worktree,
    // so env!("CARGO_MANIFEST_DIR") may point at a stale directory (ADR-024 R9).
    std::env::var_os("CARGO_MANIFEST_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
}

/// `contracts/sql/lock_order.txt`, one table per non-empty trimmed line.
pub fn lock_order() -> Vec<String> {
    let path = manifest_dir().join("../../contracts/sql/lock_order.txt");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// 1-based rank of `table` in `order` (its line in `lock_order.txt`).
pub fn rank(order: &[String], table: &str) -> Option<usize> {
    order.iter().position(|t| t == table).map(|i| i + 1)
}

fn ident_after(words: &[&str], key: &str) -> Option<String> {
    let i = words.iter().position(|w| w.eq_ignore_ascii_case(key))?;
    let w = words.get(i + 1)?;
    let t: String = w
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    (!t.is_empty()).then_some(t)
}

/// Table and mode of one statement; `Ok(None)` for a plain `SELECT`.
pub fn classify(sql: &str) -> Result<Option<(String, Mode)>, String> {
    let words: Vec<&str> = sql.split_whitespace().collect();
    let upper = format!(" {} ", words.join(" ").to_ascii_uppercase());
    let first = words
        .first()
        .map(|w| w.to_ascii_uppercase())
        .unwrap_or_default();
    let table = |key: &str| ident_after(&words, key).ok_or(format!("no table after {key}: {sql}"));
    match first.as_str() {
        "INSERT" => Ok(Some((table("INTO")?, Mode::Insert))),
        "UPDATE" => Ok(Some((table("UPDATE")?, Mode::Update))),
        "DELETE" => Ok(Some((table("FROM")?, Mode::Delete))),
        "SELECT" => {
            let mode = if upper.contains(" FOR NO KEY UPDATE ") {
                Mode::ForNoKeyUpdate
            } else if upper.contains(" FOR UPDATE ") {
                Mode::ForUpdate
            } else if upper.contains(" FOR KEY SHARE ") {
                Mode::ForKeyShare
            } else if upper.contains(" FOR SHARE ") {
                Mode::ForShare
            } else {
                return Ok(None);
            };
            Ok(Some((table("FROM")?, mode)))
        }
        _ => Err(format!("not a classifiable statement: {sql}")),
    }
}

/// Every `const NAME: &str = "..";` (incl. `pub(crate) const`) of `src`, its string pieces joined.
pub fn sql_consts(src: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut rest = src;
    while let Some(i) = rest.find("const ") {
        let boundary = rest[..i]
            .chars()
            .next_back()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        rest = &rest[i + "const ".len()..];
        if !boundary {
            continue;
        }
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        let after = rest[name.len()..].trim_start();
        let Some(after) = after.strip_prefix(':') else {
            continue;
        };
        let Some(after) = after.trim_start().strip_prefix("&str") else {
            continue;
        };
        let Some(after) = after.trim_start().strip_prefix('=') else {
            continue;
        };
        let (sql, tail) = literals(after);
        out.insert(name, sql);
        rest = tail;
    }
    out
}

/// The string literals of an initializer up to its `;`, joined, and the text after the `;`.
fn literals(s: &str) -> (String, &str) {
    let mut sql = String::new();
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            ';' => return (sql, &s[i + 1..]),
            '"' => {
                while let Some((_, c)) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' => match chars.next() {
                            // Line continuation: the newline and the next line's indent are dropped.
                            Some((_, '\n')) => {
                                while chars.peek().is_some_and(|(_, c)| c.is_whitespace()) {
                                    chars.next();
                                }
                            }
                            Some((_, 'n')) => sql.push('\n'),
                            Some((_, 't')) => sql.push('\t'),
                            Some((_, other)) => sql.push(other),
                            None => {}
                        },
                        other => sql.push(other),
                    }
                }
            }
            _ => {}
        }
    }
    (sql, "")
}

/// `src` with `//` comments blanked (string literals kept), so a const named in a comment is not
/// read as a use.
fn strip_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut chars = src.chars().peekable();
    let mut in_str = false;
    while let Some(c) = chars.next() {
        if in_str {
            out.push(c);
            if c == '\\' {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        if c == '"' {
            in_str = true;
            out.push(c);
        } else if c == '/' && chars.peek() == Some(&'/') {
            while chars.peek().is_some_and(|c| *c != '\n') {
                chars.next();
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The `{ .. }` body of the first `async fn <name>(` in `src` at or after `from`.
pub fn fn_body<'a>(src: &'a str, from: &str, name: &str) -> Result<&'a str, String> {
    let start = src.find(from).ok_or(format!("no `{from}` in commit.rs"))?;
    let sig = format!("async fn {name}(");
    let at = src[start..]
        .find(&sig)
        .map(|i| start + i)
        .ok_or(format!("no `{sig}` in commit.rs"))?;
    let open = src[at..]
        .find('{')
        .map(|i| at + i)
        .ok_or(format!("no body of `{name}`"))?;
    let mut depth = 0usize;
    let mut in_str = false;
    let mut escaped = false;
    for (i, c) in src[open..].char_indices() {
        if in_str {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(&src[open..=open + i]);
                }
            }
            _ => {}
        }
    }
    Err(format!("unclosed body of `{name}`"))
}

/// One reference in a body, at its byte offset: a SQL const or a `lock_trades(` call.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Use {
    Const(String),
    LockTrades,
}

fn uses(body: &str, consts: &BTreeMap<String, String>) -> Vec<(usize, Use)> {
    let mut out = Vec::new();
    let bytes = body.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    while i < bytes.len() {
        let c = bytes[i];
        if in_str {
            match c {
                b'\\' => i += 1,
                b'"' => in_str = false,
                _ => {}
            }
            i += 1;
            continue;
        }
        if c == b'"' {
            in_str = true;
            i += 1;
        } else if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &body[start..i];
            if consts.contains_key(word) {
                out.push((start, Use::Const(word.to_owned())));
            } else if word == "lock_trades" && body[i..].trim_start().starts_with('(') {
                out.push((start, Use::LockTrades));
            }
        } else if c.is_ascii_digit() {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// The locking steps of `body` in source order, each with its offset; `lock_trades(` inlines
/// `inline`. A const that does not classify is an `unknown` finding.
fn walk(
    body: &str,
    consts: &BTreeMap<String, String>,
    inline: &[(usize, Step)],
    findings: &mut Vec<Finding>,
) -> Vec<(usize, Step)> {
    let mut out = Vec::new();
    for (at, u) in uses(body, consts) {
        match u {
            Use::LockTrades => out.extend(inline.iter().map(|(_, s)| (at, s.clone()))),
            Use::Const(name) => match classify(&consts[&name]) {
                Ok(Some((table, mode))) => out.push((
                    at,
                    Step {
                        konst: name,
                        table,
                        mode,
                    },
                )),
                Ok(None) => {}
                Err(e) => findings.push(Finding {
                    rule: "unknown",
                    msg: format!("unknown: {name}: {e}"),
                }),
            },
        }
    }
    out
}

/// Consecutive steps on the same table in the same mode folded into one (`INSERT` and
/// `INSERT_NO_PACKAGE` are one allocation insert).
pub fn fold(steps: &[Step]) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::new();
    for s in steps {
        if out
            .last()
            .is_none_or(|l| l.table != s.table || l.mode != s.mode)
        {
            out.push(s.clone());
        }
    }
    out
}

/// The `sort-*` rule: `sort` appears in `body` before the first step that matches `hit`.
fn sorted_before(
    body: &str,
    steps: &[(usize, Step)],
    hit: impl Fn(&Step) -> bool,
    sort: &str,
    rule: &'static str,
    func: &str,
    findings: &mut Vec<Finding>,
) {
    let Some((at, step)) = steps.iter().find(|(_, s)| hit(s)) else {
        return;
    };
    if !body[..*at].contains(sort) {
        findings.push(Finding {
            rule,
            msg: format!(
                "{rule}: {func} has no `{sort}` before {} ({} {:?})",
                step.konst, step.table, step.mode
            ),
        });
    }
}

/// Lints `src` (the text of `src/pg/commit.rs` or a modified copy): the steps of `save` with
/// `lock_trades` inlined, and every finding. An empty finding list is a pass.
pub fn lint_source(order: &[String], src: &str) -> (Vec<Step>, Vec<Finding>) {
    let mut findings = Vec::new();
    let code = strip_comments(src);
    let consts = sql_consts(&code);
    let bodies = fn_body(&code, "", "lock_trades")
        .and_then(|l| fn_body(&code, "impl CommitStore for", "save").map(|s| (l, s)));
    let (lock_body, save_body) = match bodies {
        Ok(b) => b,
        Err(e) => {
            findings.push(Finding {
                rule: "source",
                msg: format!("source: {e}"),
            });
            return (Vec::new(), findings);
        }
    };
    let lock_steps = walk(lock_body, &consts, &[], &mut findings);
    sorted_before(
        lock_body,
        &lock_steps,
        |s| s.table == "trade",
        TRADE_SORT,
        "sort-trade",
        "lock_trades",
        &mut findings,
    );
    let save_steps = walk(save_body, &consts, &lock_steps, &mut findings);
    sorted_before(
        save_body,
        &save_steps,
        |s| s.table == "allocation" && s.mode == Mode::Insert,
        BAR_SORT,
        "sort-bar",
        "save",
        &mut findings,
    );
    let steps: Vec<Step> = save_steps.into_iter().map(|(_, s)| s).collect();
    let mut high: Option<(usize, &Step)> = None;
    for s in &steps {
        let Some(r) = rank(order, &s.table) else {
            findings.push(Finding {
                rule: "unknown",
                msg: format!(
                    "unknown: {} touches table `{}`, which is not in lock_order.txt",
                    s.konst, s.table
                ),
            });
            continue;
        };
        match high {
            Some((h, hs)) if r < h => findings.push(Finding {
                rule: "order",
                msg: format!(
                    "order: {} {:?} on {} (rank {r}) after {} {:?} on {} (rank {h})",
                    s.konst, s.mode, s.table, hs.konst, hs.mode, hs.table
                ),
            }),
            _ => high = Some((r, s)),
        }
    }
    let folded = fold(&steps);
    let shape: Vec<(&str, Mode)> = folded.iter().map(|s| (s.table.as_str(), s.mode)).collect();
    if shape != [("trade", Mode::ForShare), ("allocation", Mode::Insert)] {
        findings.push(Finding {
            rule: "sequence",
            msg: format!(
                "sequence: save is {:?}, want [(\"trade\", ForShare), (\"allocation\", Insert)]",
                folded
                    .iter()
                    .map(|s| format!("{} {} {:?}", s.konst, s.table, s.mode))
                    .collect::<Vec<_>>()
            ),
        });
    }
    (steps, findings)
}

/// The rule of `toolaah-db`'s `check_lock_order` over `order`: table ranks never decrease and keys
/// strictly increase within one table. Every inversion, naming both pairs and their ranks.
pub fn check_lock_order(order: &[String], seq: &[(String, i64)]) -> Vec<String> {
    let mut out = Vec::new();
    let mut prev: Option<(usize, &str, i64)> = None;
    for (table, key) in seq {
        let Some(r) = rank(order, table) else {
            out.push(format!("lock order: unknown table ({table}, {key})"));
            continue;
        };
        if let Some((pr, pt, pk)) = prev
            && (r < pr || (r == pr && *key <= pk))
        {
            out.push(format!(
                "lock order: ({table}, {key}) rank {r} after ({pt}, {pk}) rank {pr}"
            ));
        }
        prev = Some((r, table, *key));
    }
    out
}

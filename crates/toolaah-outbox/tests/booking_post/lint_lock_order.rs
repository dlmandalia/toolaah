//! Path-aware F8 lock-order lint (04-lld/08-delta-v042-txn.md §1; R3-2 / C-R3-lint).
//!
//! Inputs: every `src/booking_post/txn/*.rs` and `contracts/sql/lock_order.txt`, read with std file
//! IO and a hand-written tokenizer (comments skipped, string literals kept). The SQL of a statement
//! is the string literal passed to `sqlx::query(` / `query_as(` / `query_scalar(`. Mapped:
//! `SELECT .. FOR UPDATE | FOR SHARE | FOR NO KEY UPDATE | FOR KEY SHARE` (table after the first
//! `FROM`), `UPDATE`, `INSERT INTO` (with or without `ON CONFLICT`) and `DELETE FROM`.
//!
//! Each fn is split into linearized paths: common prefix + one arm + common suffix, for `if`/`else`,
//! `match` arms, `let .. else`, loops (0, 1 or 2 rounds), early `return`, and same-file helper fns
//! (inlined at the call site; their `return` ends only the helper). Sibling arms are never joined.
//! `ROLLBACK TO SAVEPOINT x` drops the statements since `SAVEPOINT x` from the path: Postgres releases
//! the locks taken after the savepoint, and keeps the ones before it (R3-1).
//!
//! A path fails when the `lock_order.txt` index decreases, when a mapped table is in neither
//! `lock_order.txt` nor `SIDE_TABLES`, or when a side-table statement comes before the
//! `booking_post` lock on that path.
//!
//! **Targets** (CR-095). A [`Target`] sets, per linted file:
//! - extra files, each mapped to a module name: `sqlx::query*(IDENT)` resolves `IDENT` to a
//!   `const IDENT: &str = "<literal>"` of the linted file or an extra file (the linted file wins),
//!   and `module::f(` inlines `f` from that module's file;
//! - a method map: a `.method(` call whose name is in it adds the mapped consts' SQL, in order;
//! - exempt tables: outside F8, dropped from the path, never ordered, no `booking_post`
//!   prerequisite;
//! - the opt-in re-touch rule (as `toolaah-docs/tests/invoice/lint.rs`): an `UPDATE <t>` is not
//!   order-checked when `<t>` was locked `FOR UPDATE` or `FOR NO KEY UPDATE` earlier on the path.
//!
//! [`Target::booking_post`] is the lint above with none of these. [`Target::do_store`] lints
//! `toolaah-do/src/pg/store.rs` (`pack`, `reissue_do`) with the `link` and `series` modules, exempt
//! `asset`, `asset_chunk` and `do_collector`, and re-touch on. [`Target::invoice_txn`] lints
//! `toolaah-docs/src/invoice/txn.rs` through a map of every `InvoiceStore` and `InvoiceAdjust`
//! method to the `invoice/sql.rs` consts its doc names, with re-touch on and no exempt table. The
//! negative fixtures in `fixtures/` run under the DO target. An unresolved `sqlx::query*(IDENT)` is
//! an error.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::manifest_dir;

/// Tables outside F8, not ordered against it, written only after the `booking_post` lock.
pub const SIDE_TABLES: [&str; 1] = ["booking_alert"];

/// Most paths one fn may have before the lint gives up (and fails).
const MAX_PATHS: usize = 20_000;
/// Deepest helper inlining.
const MAX_INLINE: usize = 8;

/// Per-target lint settings (module doc).
#[derive(Clone, Debug, Default)]
pub struct Target {
    /// `(module, file)`: consts are looked up here too, and `module::f(` inlines `f` from `file`.
    pub files: Vec<(&'static str, PathBuf)>,
    /// `.method(` names and the consts whose SQL each one runs, in order.
    pub methods: Vec<(&'static str, Vec<&'static str>)>,
    /// Tables outside F8 for this target.
    pub exempt: Vec<&'static str>,
    /// An `UPDATE <t>` after `<t> FOR UPDATE | FOR NO KEY UPDATE` on the path is not order-checked.
    pub retouch: bool,
}

impl Target {
    /// The booking_post txn lint: no extra file, no method map, no exempt table, no re-touch.
    pub fn booking_post() -> Target {
        Target::default()
    }

    /// `toolaah-do/src/pg/store.rs`: the pack and `-Rk` reissue txns.
    pub fn do_store() -> Target {
        let pg = manifest_dir().join("../toolaah-do/src/pg");
        Target {
            files: vec![
                ("link", pg.join("link.rs")),
                ("series", pg.join("series.rs")),
            ],
            methods: Vec::new(),
            exempt: vec!["asset", "asset_chunk", "do_collector"],
            retouch: true,
        }
    }

    /// `toolaah-docs/src/invoice/txn.rs`: every `InvoiceStore` / `InvoiceAdjust` method mapped to
    /// the `sql.rs` consts its doc comment names (unlocked reads map to those reads).
    pub fn invoice_txn() -> Target {
        let sql = manifest_dir().join("../toolaah-docs/src/invoice/sql.rs");
        Target {
            files: vec![("sql", sql)],
            methods: vec![
                ("read_invoices", vec!["INVOICE_READ"]),
                ("lock_trades", vec!["TRADE_SHARE"]),
                ("insert_received", vec!["INVOICE_INSERT"]),
                ("insert_bars", vec!["INVOICE_BAR_INSERT"]),
                ("lock_received", vec!["INVOICE_LOCK_RECEIVED"]),
                ("savepoint_first_current", vec!["SAVEPOINT_FIRST_CURRENT"]),
                ("cas_first_current", vec!["INVOICE_FIRST_CURRENT_CAS"]),
                ("rollback_first_current", vec!["ROLLBACK_FIRST_CURRENT"]),
                ("enqueue_lks", vec!["OUTBOX_NOTIFY_LKS"]),
                ("append_events", vec!["LEDGER_HEAD"]),
                ("lock_msg_claim", vec!["MSG_CLAIM_LOCK"]),
                ("lock_pair", vec!["INVOICE_LOCK_PAIR"]),
                ("share_bind_prompt", vec!["BIND_PROMPT_SHARE"]),
                ("do_current_rev", vec!["DO_CURRENT_REV"]),
                ("cas_supersede_old", vec!["INVOICE_SUPERSEDE_OLD_CAS"]),
                ("cas_current_new", vec!["INVOICE_CURRENT_NEW_CAS"]),
                ("share_settlements", vec!["SETTLEMENT_SHARE"]),
                ("enqueue_sheet_mirror", vec!["OUTBOX_SHEET_MIRROR"]),
                ("share_received", vec!["INVOICE_SHARE_RECEIVED"]),
                ("insert_bind_prompt", vec!["BIND_PROMPT_INSERT"]),
                ("read_bind_token", vec!["BIND_PROMPT_READ_TOKEN"]),
                (
                    "adjust",
                    vec![
                        "ADJUST_READ",
                        "NOTE_LOCK_BY_REF",
                        "NOTE_ADJUST",
                        "ADJUST_INSERT",
                    ],
                ),
                ("existing", vec!["ADJUST_READ"]),
            ],
            exempt: Vec::new(),
            retouch: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Ident(String),
    Str(String),
    Punct(String),
    Other,
}

#[derive(Clone, Debug)]
struct T {
    tok: Tok,
    line: usize,
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Rust source to tokens: comments dropped, string literals unescaped, everything else coarse.
fn tokenize(src: &str) -> Vec<T> {
    let c: Vec<char> = src.chars().collect();
    let at = |i: usize| c.get(i).copied().unwrap_or('\0');
    let mut out = Vec::new();
    let mut i = 0;
    let mut line = 1;
    while i < c.len() {
        let ch = c[i];
        if ch == '\n' {
            line += 1;
            i += 1;
        } else if ch.is_whitespace() {
            i += 1;
        } else if ch == '/' && at(i + 1) == '/' {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
        } else if ch == '/' && at(i + 1) == '*' {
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
                    if c[i] == '\n' {
                        line += 1;
                    }
                    i += 1;
                }
            }
        } else if (ch == 'r' || (ch == 'b' && at(i + 1) == 'r'))
            && matches!(at(i + 1 + usize::from(ch == 'b')), '"' | '#')
            && {
                let mut j = i + 1 + usize::from(ch == 'b');
                while at(j) == '#' {
                    j += 1;
                }
                at(j) == '"'
            }
        {
            let start_line = line;
            let mut j = i + 1 + usize::from(ch == 'b');
            let mut hashes = 0;
            while at(j) == '#' {
                hashes += 1;
                j += 1;
            }
            j += 1;
            let mut s = String::new();
            loop {
                if j >= c.len() {
                    break;
                }
                if c[j] == '"' && (1..=hashes).all(|k| at(j + k) == '#') {
                    j += 1 + hashes;
                    break;
                }
                if c[j] == '\n' {
                    line += 1;
                }
                s.push(c[j]);
                j += 1;
            }
            out.push(T {
                tok: Tok::Str(s),
                line: start_line,
            });
            i = j;
        } else if ch == '"' || (ch == 'b' && at(i + 1) == '"') {
            let start_line = line;
            let mut j = i + 1 + usize::from(ch == 'b');
            let mut s = String::new();
            while j < c.len() && c[j] != '"' {
                if c[j] == '\\' {
                    let next = at(j + 1);
                    if next == '\n' {
                        line += 1;
                        j += 2;
                        while j < c.len() && c[j].is_whitespace() {
                            if c[j] == '\n' {
                                line += 1;
                            }
                            j += 1;
                        }
                        continue;
                    }
                    s.push(if next == 'n' { '\n' } else { next });
                    j += 2;
                    continue;
                }
                if c[j] == '\n' {
                    line += 1;
                }
                s.push(c[j]);
                j += 1;
            }
            out.push(T {
                tok: Tok::Str(s),
                line: start_line,
            });
            i = j + 1;
        } else if ch == '\'' || (ch == 'b' && at(i + 1) == '\'') {
            let j = i + usize::from(ch == 'b');
            if at(j + 1) == '\\' {
                let mut k = j + 3;
                while k < c.len() && c[k] != '\'' {
                    k += 1;
                }
                i = k + 1;
            } else if at(j + 2) == '\'' {
                i = j + 3;
            } else {
                i = j + 1;
                while i < c.len() && is_ident(c[i]) {
                    i += 1;
                }
            }
            out.push(T {
                tok: Tok::Other,
                line,
            });
        } else if is_ident_start(ch) {
            let mut j = i;
            while j < c.len() && is_ident(c[j]) {
                j += 1;
            }
            out.push(T {
                tok: Tok::Ident(c[i..j].iter().collect()),
                line,
            });
            i = j;
        } else if ch.is_ascii_digit() {
            while i < c.len() && is_ident(c[i]) {
                i += 1;
            }
            out.push(T {
                tok: Tok::Other,
                line,
            });
        } else {
            let two: String = [ch, at(i + 1)].iter().collect();
            let p = if two == "::" || two == "=>" {
                i += 2;
                two
            } else {
                i += 1;
                ch.to_string()
            };
            out.push(T {
                tok: Tok::Punct(p),
                line,
            });
        }
    }
    out
}

#[derive(Clone, Debug)]
enum Node {
    Sql(String, usize),
    Call(String),
    /// `module::f(`: `f` in the file at this index.
    ModCall(usize, String),
    Branch(Vec<Vec<Node>>),
    Return,
}

#[derive(Clone, Debug)]
struct FnDef {
    /// Index of the source file: 0 is the linted file, then the target's extra files.
    file: usize,
    module: Vec<String>,
    name: String,
    body: Vec<Node>,
}

struct Parser<'a> {
    t: &'a [T],
    file: usize,
    /// Fn names per source file.
    names: &'a [HashSet<String>],
    /// Module name to source file index.
    modules: &'a HashMap<&'static str, usize>,
    /// `const NAME: &str = "<literal>"` of every source file.
    consts: &'a HashMap<String, String>,
    /// Mapped `.method(` names to their SQL.
    methods: &'a HashMap<&'static str, Vec<String>>,
    /// `sqlx::query*(IDENT)` with no const `IDENT`.
    unresolved: RefCell<Vec<String>>,
}

const KEYWORDS: [&str; 12] = [
    "if", "match", "for", "while", "loop", "return", "else", "let", "fn", "Some", "Ok", "Err",
];

impl Parser<'_> {
    fn is_punct(&self, i: usize, p: &str) -> bool {
        matches!(self.t.get(i), Some(T { tok: Tok::Punct(x), .. }) if x == p)
    }

    fn ident(&self, i: usize) -> Option<&str> {
        match self.t.get(i) {
            Some(T {
                tok: Tok::Ident(x), ..
            }) => Some(x.as_str()),
            _ => None,
        }
    }

    /// Index of the token closing the bracket opened at `open`.
    fn close(&self, open: usize) -> usize {
        let (o, c) = match &self.t[open].tok {
            Tok::Punct(p) if p == "(" => ("(", ")"),
            Tok::Punct(p) if p == "[" => ("[", "]"),
            _ => ("{", "}"),
        };
        let mut depth = 0usize;
        for i in open..self.t.len() {
            if self.is_punct(i, o) {
                depth += 1;
            } else if self.is_punct(i, c) {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
        }
        self.t.len()
    }

    /// First index in `lo..hi` where `want` holds outside nested `()`/`[]` (and `{}` if `braces`).
    fn find0(&self, lo: usize, hi: usize, braces: bool, want: &dyn Fn(&Tok) -> bool) -> usize {
        let mut depth = 0i32;
        for (i, t) in self.t.iter().enumerate().take(hi).skip(lo) {
            let tok = &t.tok;
            if depth == 0 && want(tok) {
                return i;
            }
            if let Tok::Punct(p) = tok {
                match p.as_str() {
                    "(" | "[" => depth += 1,
                    ")" | "]" => depth -= 1,
                    "{" if braces => depth += 1,
                    "}" if braces => depth -= 1,
                    _ => {}
                }
            }
            if depth < 0 {
                return i;
            }
        }
        hi
    }

    /// `(file, f)` when `m` is a target module and the token at `at` names a fn of its file.
    fn mod_fn(&self, m: &str, at: usize) -> Option<(usize, String)> {
        let file = *self.modules.get(m)?;
        let f = self.ident(at)?;
        self.names[file].contains(f).then(|| (file, f.to_owned()))
    }

    fn brace_open(tok: &Tok) -> bool {
        matches!(tok, Tok::Punct(p) if p == "{")
    }

    /// Top-level items in `lo..hi`: fns, `mod x { }`, and other blocks (impls) walked for fns.
    fn items(&self, lo: usize, hi: usize, module: &[String], out: &mut Vec<FnDef>) {
        let mut i = lo;
        while i < hi {
            if self.ident(i) == Some("mod") && self.is_punct(i + 2, "{") {
                let name = self.ident(i + 1).unwrap_or_default().to_owned();
                let end = self.close(i + 2);
                let mut inner = module.to_vec();
                inner.push(name);
                self.items(i + 3, end, &inner, out);
                i = end + 1;
            } else if self.ident(i) == Some("fn") && self.ident(i + 1).is_some() {
                let name = self.ident(i + 1).unwrap_or_default().to_owned();
                let open = self.find0(i + 2, hi, false, &|t| {
                    Self::brace_open(t) || matches!(t, Tok::Punct(p) if p == ";")
                });
                if open >= hi || !self.is_punct(open, "{") {
                    i = open + 1;
                    continue;
                }
                let end = self.close(open);
                let body = self.seq(open + 1, end);
                out.push(FnDef {
                    file: self.file,
                    module: module.to_vec(),
                    name,
                    body,
                });
                i = end + 1;
            } else if self.is_punct(i, "{") {
                let end = self.close(i);
                self.items(i + 1, end, module, out);
                i = end + 1;
            } else {
                i += 1;
            }
        }
    }

    fn block(&self, open: usize) -> (Vec<Node>, usize) {
        let end = self.close(open);
        (self.seq(open + 1, end), end + 1)
    }

    fn seq(&self, lo: usize, hi: usize) -> Vec<Node> {
        let mut out = Vec::new();
        let mut i = lo;
        while i < hi {
            match self.ident(i) {
                Some("sqlx")
                    if self.is_punct(i + 1, "::")
                        && matches!(
                            self.ident(i + 2),
                            Some("query" | "query_as" | "query_scalar")
                        ) =>
                {
                    let mut j = i + 3;
                    if self.is_punct(j, "::") && self.is_punct(j + 1, "<") {
                        let mut depth = 0;
                        j += 1;
                        while j < hi {
                            if self.is_punct(j, "<") {
                                depth += 1;
                            } else if self.is_punct(j, ">") {
                                depth -= 1;
                                if depth == 0 {
                                    j += 1;
                                    break;
                                }
                            }
                            j += 1;
                        }
                    }
                    if self.is_punct(j, "(")
                        && let Some(T {
                            tok: Tok::Str(s),
                            line,
                        }) = self.t.get(j + 1)
                    {
                        out.push(Node::Sql(s.clone(), *line));
                    } else if self.is_punct(j, "(")
                        && self.is_punct(j + 2, ")")
                        && let Some(name) = self.ident(j + 1)
                    {
                        let line = self.t[j + 1].line;
                        match self.consts.get(name) {
                            Some(sql) => out.push(Node::Sql(sql.clone(), line)),
                            None => self
                                .unresolved
                                .borrow_mut()
                                .push(format!(":{line}: unresolved SQL const {name}")),
                        }
                    }
                    i = j;
                }
                Some("if") => {
                    let (nodes, next) = self.parse_if(i, hi);
                    out.extend(nodes);
                    i = next;
                }
                Some("match") => {
                    let open = self.find0(i + 1, hi, false, &Self::brace_open);
                    out.extend(self.seq(i + 1, open));
                    if open >= hi || !self.is_punct(open, "{") {
                        i = open;
                        continue;
                    }
                    let end = self.close(open);
                    out.push(Node::Branch(self.arms(open + 1, end)));
                    i = end + 1;
                }
                Some("for" | "while") => {
                    let open = self.find0(i + 1, hi, false, &Self::brace_open);
                    out.extend(self.seq(i + 1, open));
                    if open >= hi || !self.is_punct(open, "{") {
                        i = open;
                        continue;
                    }
                    let (body, next) = self.block(open);
                    let twice = [body.clone(), body.clone()].concat();
                    out.push(Node::Branch(vec![Vec::new(), body, twice]));
                    i = next;
                }
                Some("loop") if self.is_punct(i + 1, "{") => {
                    let (body, next) = self.block(i + 1);
                    let twice = [body.clone(), body.clone()].concat();
                    out.push(Node::Branch(vec![body, twice]));
                    i = next;
                }
                Some("return") => {
                    let end =
                        self.find0(i + 1, hi, true, &|t| matches!(t, Tok::Punct(p) if p == ";"));
                    out.extend(self.seq(i + 1, end));
                    out.push(Node::Return);
                    i = end;
                }
                Some("else") if self.is_punct(i + 1, "{") => {
                    let (body, next) = self.block(i + 1);
                    out.push(Node::Branch(vec![Vec::new(), body]));
                    i = next;
                }
                Some(m)
                    if self.is_punct(i + 1, "::")
                        && self.is_punct(i + 3, "(")
                        && !(i > 0
                            && (self.is_punct(i - 1, ".") || self.is_punct(i - 1, "::")))
                        && self.mod_fn(m, i + 2).is_some() =>
                {
                    if let Some((file, f)) = self.mod_fn(m, i + 2) {
                        out.push(Node::ModCall(file, f));
                    }
                    i += 3;
                }
                Some(name)
                    if i > 0
                        && self.is_punct(i - 1, ".")
                        && self.is_punct(i + 1, "(")
                        && self.methods.contains_key(name) =>
                {
                    let line = self.t[i].line;
                    for sql in &self.methods[name] {
                        out.push(Node::Sql(sql.clone(), line));
                    }
                    i += 1;
                }
                Some(name)
                    if self.is_punct(i + 1, "(")
                        && self.names[self.file].contains(name)
                        && !KEYWORDS.contains(&name)
                        && !(i > 0
                            && (self.is_punct(i - 1, ".") || self.is_punct(i - 1, "::"))) =>
                {
                    out.push(Node::Call(name.to_owned()));
                    i += 1;
                }
                _ if self.is_punct(i, "{") => {
                    let (body, next) = self.block(i);
                    out.extend(body);
                    i = next;
                }
                _ => i += 1,
            }
        }
        out
    }

    fn parse_if(&self, i: usize, hi: usize) -> (Vec<Node>, usize) {
        // `if let PAT = ..`: a brace in PAT (a struct pattern) is not the block.
        let mut from = i + 1;
        if self.ident(i + 1) == Some("let") {
            let eq = self.find0(i + 2, hi, true, &|t| matches!(t, Tok::Punct(p) if p == "="));
            if eq < hi {
                from = eq;
            }
        }
        let open = self.find0(from, hi, false, &Self::brace_open);
        let mut nodes = self.seq(i + 1, open);
        if open >= hi || !self.is_punct(open, "{") {
            return (nodes, open);
        }
        let (then, mut next) = self.block(open);
        let mut other = Vec::new();
        if self.ident(next) == Some("else") {
            if self.ident(next + 1) == Some("if") {
                let (n, after) = self.parse_if(next + 1, hi);
                other = n;
                next = after;
            } else if self.is_punct(next + 1, "{") {
                let (n, after) = self.block(next + 1);
                other = n;
                next = after;
            }
        }
        nodes.push(Node::Branch(vec![then, other]));
        (nodes, next)
    }

    fn arms(&self, lo: usize, hi: usize) -> Vec<Vec<Node>> {
        let mut arms = Vec::new();
        let mut i = lo;
        while i < hi {
            let arrow = self.find0(i, hi, true, &|t| matches!(t, Tok::Punct(p) if p == "=>"));
            if arrow >= hi {
                break;
            }
            let start = arrow + 1;
            if self.is_punct(start, "{") {
                let (body, next) = self.block(start);
                arms.push(body);
                i = if self.is_punct(next, ",") {
                    next + 1
                } else {
                    next
                };
            } else {
                let end = self.find0(start, hi, true, &|t| matches!(t, Tok::Punct(p) if p == ","));
                arms.push(self.seq(start, end));
                i = end + 1;
            }
        }
        arms
    }
}

/// How a mapped statement takes its row locks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Mode {
    ForUpdate,
    ForNoKeyUpdate,
    ForShare,
    ForKeyShare,
    Insert,
    Update,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Step {
    Table(String, usize, Mode),
    Mark(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct LPath {
    steps: Vec<Step>,
    done: bool,
}

enum Stmt {
    Table(String, Mode),
    Savepoint(String),
    Rollback(String),
}

fn first_ident(s: &str) -> String {
    s.trim_start()
        .trim_start_matches('"')
        .chars()
        .take_while(|c| is_ident(*c))
        .collect::<String>()
        .to_ascii_lowercase()
}

/// The table a statement locks or writes and how, or a savepoint marker; `None` for unmapped SQL.
fn classify(sql: &str) -> Option<Stmt> {
    let norm = sql.split_whitespace().collect::<Vec<_>>().join(" ");
    let up = norm.to_ascii_uppercase();
    if let Some(rest) = up.strip_prefix("SAVEPOINT ") {
        return Some(Stmt::Savepoint(first_ident(rest)));
    }
    if let Some(rest) = up.strip_prefix("ROLLBACK TO ") {
        let rest = rest.strip_prefix("SAVEPOINT ").unwrap_or(rest);
        return Some(Stmt::Rollback(first_ident(rest)));
    }
    let after = |kw: &str| up.find(kw).map(|p| first_ident(&norm[p + kw.len()..]));
    if up.starts_with("SELECT ") || up.starts_with("WITH ") {
        let locks = [
            (" FOR UPDATE", Mode::ForUpdate),
            (" FOR SHARE", Mode::ForShare),
            (" FOR NO KEY UPDATE", Mode::ForNoKeyUpdate),
            (" FOR KEY SHARE", Mode::ForKeyShare),
        ];
        if let Some((_, mode)) = locks.iter().find(|(l, _)| up.contains(l)) {
            return after(" FROM ").map(|t| Stmt::Table(t, *mode));
        }
        return None;
    }
    if up.starts_with("UPDATE ") {
        return after("UPDATE ").map(|t| Stmt::Table(t, Mode::Update));
    }
    if up.starts_with("INSERT INTO ") {
        return after("INSERT INTO ").map(|t| Stmt::Table(t, Mode::Insert));
    }
    if up.starts_with("DELETE FROM ") {
        return after("DELETE FROM ").map(|t| Stmt::Table(t, Mode::Delete));
    }
    None
}

/// What every walk step needs: all parsed fns and the target's exempt tables.
struct Walk<'a> {
    fns: &'a [FnDef],
    exempt: &'a [&'static str],
}

fn walk(
    w: &Walk<'_>,
    file: usize,
    module: &[String],
    nodes: &[Node],
    paths: Vec<LPath>,
    depth: usize,
) -> Vec<LPath> {
    let mut cur = paths;
    for node in nodes {
        let (done, live): (Vec<LPath>, Vec<LPath>) = cur.into_iter().partition(|p| p.done);
        let next: Vec<LPath> = match node {
            Node::Sql(sql, line) => live
                .into_iter()
                .map(|mut p| {
                    match classify(sql) {
                        Some(Stmt::Table(t, _)) if w.exempt.contains(&t.as_str()) => {}
                        Some(Stmt::Table(t, mode)) => p.steps.push(Step::Table(t, *line, mode)),
                        Some(Stmt::Savepoint(n)) => p.steps.push(Step::Mark(n)),
                        Some(Stmt::Rollback(n)) => {
                            let mark = Step::Mark(n);
                            if let Some(pos) = p.steps.iter().rposition(|s| *s == mark) {
                                p.steps.truncate(pos + 1);
                            }
                        }
                        None => {}
                    }
                    p
                })
                .collect(),
            Node::Return => live
                .into_iter()
                .map(|mut p| {
                    p.done = true;
                    p
                })
                .collect(),
            Node::Branch(arms) => arms
                .iter()
                .flat_map(|arm| walk(w, file, module, arm, live.clone(), depth))
                .collect(),
            Node::Call(name) => inline(w, resolve(w.fns, file, module, name), live, depth),
            Node::ModCall(f, name) => inline(w, resolve(w.fns, *f, &[], name), live, depth),
        };
        let mut seen = HashSet::new();
        cur = done
            .into_iter()
            .chain(next)
            .filter(|p| seen.insert(p.clone()))
            .collect();
        assert!(
            cur.len() <= MAX_PATHS,
            "path explosion in the lock-order lint"
        );
    }
    cur
}

/// Walks `f`'s body on `live`; its `return` ends only `f`. No fn (or too deep): `live` unchanged.
fn inline(w: &Walk<'_>, f: Option<&FnDef>, live: Vec<LPath>, depth: usize) -> Vec<LPath> {
    match f {
        Some(f) if depth < MAX_INLINE => walk(w, f.file, &f.module, &f.body, live, depth + 1)
            .into_iter()
            .map(|mut p| {
                p.done = false;
                p
            })
            .collect(),
        _ => live,
    }
}

/// The fn `name` of source `file` seen from `module`: same module first, then the closest parent.
fn resolve<'a>(fns: &'a [FnDef], file: usize, module: &[String], name: &str) -> Option<&'a FnDef> {
    (0..=module.len()).rev().find_map(|n| {
        fns.iter()
            .find(|f| f.file == file && f.name == name && f.module == module[..n])
    })
}

/// One linearized path of one fn.
#[derive(Clone, Debug)]
pub struct FnPath {
    pub func: String,
    /// `(table, line)` in path order.
    pub steps: Vec<(String, usize)>,
}

impl FnPath {
    /// F8 tables in order, side tables dropped, repeats of one table collapsed.
    pub fn tables(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (t, _) in &self.steps {
            if SIDE_TABLES.contains(&t.as_str()) || out.last() == Some(t) {
                continue;
            }
            out.push(t.clone());
        }
        out
    }
}

/// Lint result of one source.
#[derive(Debug, Default)]
pub struct Report {
    pub errors: Vec<String>,
    pub paths: Vec<FnPath>,
}

/// Every `fn <name>` in `toks`.
fn fn_names(toks: &[T]) -> HashSet<String> {
    toks.windows(2)
        .filter_map(|w| match (&w[0].tok, &w[1].tok) {
            (Tok::Ident(f), Tok::Ident(n)) if f == "fn" => Some(n.clone()),
            _ => None,
        })
        .collect()
}

/// Every `const NAME: <type> = "<literal>";` in `toks`.
fn const_strs(toks: &[T]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for (i, t) in toks.iter().enumerate() {
        let (
            Tok::Ident(kw),
            Some(T {
                tok: Tok::Ident(name),
                ..
            }),
        ) = (&t.tok, toks.get(i + 1))
        else {
            continue;
        };
        if kw != "const" {
            continue;
        }
        let Some(eq) = toks[i + 2..]
            .iter()
            .position(|t| matches!(&t.tok, Tok::Punct(p) if p == "=" || p == ";"))
            .map(|k| i + 2 + k)
        else {
            continue;
        };
        if let (Tok::Punct(p), Some(Tok::Str(sql)), Some(Tok::Punct(end))) = (
            &toks[eq].tok,
            toks.get(eq + 1).map(|t| &t.tok),
            toks.get(eq + 2).map(|t| &t.tok),
        ) && p == "="
            && end == ";"
        {
            out.insert(name.clone(), sql.clone());
        }
    }
    out
}

/// Lints `src` (labelled `label`) against `order` under the booking_post target.
pub fn lint_source(label: &str, src: &str, order: &[String]) -> Report {
    lint_target(label, src, order, &Target::booking_post())
}

/// Lints `src` (labelled `label`) against `order` under `target`.
pub fn lint_target(label: &str, src: &str, order: &[String], target: &Target) -> Report {
    let mut texts = vec![src.to_owned()];
    for (_, path) in &target.files {
        texts.push(fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())));
    }
    let toks: Vec<Vec<T>> = texts.iter().map(|s| tokenize(s)).collect();
    let names: Vec<HashSet<String>> = toks.iter().map(|t| fn_names(t)).collect();
    let mut consts = HashMap::new();
    for t in toks.iter().skip(1) {
        consts.extend(const_strs(t));
    }
    consts.extend(const_strs(&toks[0]));
    let modules: HashMap<&'static str, usize> = target
        .files
        .iter()
        .enumerate()
        .map(|(k, (m, _))| (*m, k + 1))
        .collect();
    let methods: HashMap<&'static str, Vec<String>> = target
        .methods
        .iter()
        .map(|(m, names)| {
            let sql = names
                .iter()
                .map(|c| {
                    consts
                        .get(*c)
                        .cloned()
                        .unwrap_or_else(|| panic!("method map {m}: no const {c}"))
                })
                .collect();
            (*m, sql)
        })
        .collect();
    let mut fns = Vec::new();
    let mut report = Report::default();
    for (file, t) in toks.iter().enumerate() {
        let parser = Parser {
            t,
            file,
            names: &names,
            modules: &modules,
            consts: &consts,
            methods: &methods,
            unresolved: RefCell::new(Vec::new()),
        };
        parser.items(0, t.len(), &[], &mut fns);
        if file == 0 {
            let unresolved = parser.unresolved.into_inner();
            report
                .errors
                .extend(unresolved.into_iter().map(|e| format!("{label}{e}")));
        }
    }
    let w = Walk {
        fns: &fns,
        exempt: &target.exempt,
    };
    for f in fns.iter().filter(|f| f.file == 0) {
        let start = vec![LPath {
            steps: Vec::new(),
            done: false,
        }];
        let mut name = f.module.join("::");
        if !name.is_empty() {
            name.push_str("::");
        }
        name.push_str(&f.name);
        for p in walk(&w, 0, &f.module, &f.body, start, 0) {
            let steps: Vec<(String, usize, Mode)> = p
                .steps
                .into_iter()
                .filter_map(|s| match s {
                    Step::Table(t, l, m) => Some((t, l, m)),
                    Step::Mark(_) => None,
                })
                .collect();
            report.errors.extend(check_path(
                &format!("{label} {name}"),
                &steps,
                order,
                target.retouch,
            ));
            report.paths.push(FnPath {
                func: name.clone(),
                steps: steps.into_iter().map(|(t, l, _)| (t, l)).collect(),
            });
        }
    }
    report.errors.sort();
    report.errors.dedup();
    report
}

fn check_path(
    label: &str,
    steps: &[(String, usize, Mode)],
    order: &[String],
    retouch: bool,
) -> Vec<String> {
    let mut errors = Vec::new();
    let mut high: Option<(usize, &str, usize)> = None;
    let mut bp_locked = false;
    for (k, (table, line, mode)) in steps.iter().enumerate() {
        if SIDE_TABLES.contains(&table.as_str()) {
            if !bp_locked {
                errors.push(format!(
                    "{label}:{line}: {table} before the booking_post lock"
                ));
            }
            continue;
        }
        if retouch
            && *mode == Mode::Update
            && steps[..k]
                .iter()
                .any(|(t, _, m)| t == table && matches!(m, Mode::ForUpdate | Mode::ForNoKeyUpdate))
        {
            continue;
        }
        let Some(idx) = order.iter().position(|t| t == table) else {
            errors.push(format!("{label}:{line}: {table} is not in lock_order.txt"));
            continue;
        };
        if let Some((h, ht, hl)) = high
            && idx < h
        {
            errors.push(format!("{label}:{line}: {table} after {ht} (line {hl})"));
        }
        if high.is_none_or(|(h, _, _)| idx >= h) {
            high = Some((idx, table, *line));
        }
        bp_locked |= table == "booking_post";
    }
    errors
}

/// `contracts/sql/lock_order.txt`, one table per line.
pub fn lock_order() -> Vec<String> {
    let path = manifest_dir().join("../../contracts/sql/lock_order.txt");
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(str::to_owned)
        .collect()
}

/// Every `src/booking_post/txn/*.rs`, sorted.
pub fn txn_files() -> Vec<PathBuf> {
    let dir = manifest_dir().join("src/booking_post/txn");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .collect();
    files.sort();
    files
}

fn lint_file(path: &Path, order: &[String]) -> Report {
    lint_file_as(path, order, &Target::booking_post())
}

fn lint_file_as(path: &Path, order: &[String], target: &Target) -> Report {
    let src = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let label = path.file_name().unwrap().to_string_lossy().into_owned();
    lint_target(&label, &src, order, target)
}

fn fixture(name: &str) -> Report {
    fixture_as(name, &Target::booking_post())
}

fn fixture_as(name: &str, target: &Target) -> Report {
    lint_file_as(
        &manifest_dir()
            .join("tests/booking_post/fixtures")
            .join(name),
        &lock_order(),
        target,
    )
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn booking_post_lock_order_txt_is_read_from_contracts() {
    let order = lock_order();
    assert_eq!(order.len(), 26, "{order:?}");
    assert_eq!(&order[..2], &strings(&["msg_claim", "booking_post"])[..]);
    assert_eq!(order.last().map(String::as_str), Some("ledger_head"));
}

#[test]
fn booking_post_lock_order_lint_passes_on_real_txn_files() {
    let order = lock_order();
    let files = txn_files();
    assert!(files.len() >= 12, "txn files: {files:?}");
    let mut errors = Vec::new();
    let mut mapped = 0;
    for path in &files {
        let report = lint_file(path, &order);
        mapped += report.paths.iter().filter(|p| !p.steps.is_empty()).count();
        errors.extend(report.errors);
    }
    assert!(errors.is_empty(), "F8 violations:\n{}", errors.join("\n"));
    assert!(mapped > 20, "the lint mapped only {mapped} paths");
}

#[test]
fn booking_post_lock_order_lint_finds_sequences_a_b_d() {
    let order = lock_order();
    let dir = manifest_dir().join("src/booking_post/txn");
    let seqs = |file: &str| -> Vec<Vec<String>> {
        lint_file(&dir.join(file), &order)
            .paths
            .iter()
            .map(FnPath::tables)
            .collect()
    };
    let ack = seqs("ack_post.rs");
    let posted = strings(&[
        "booking_post",
        "trade",
        "allocation",
        "series",
        "outbox",
        "ledger_head",
    ]);
    let parked = strings(&["booking_post", "ask", "outbox", "ledger_head"]);
    assert!(ack.contains(&posted), "(a) POSTED path missing: {ack:?}");
    assert!(ack.contains(&parked), "(a) ACKED path missing: {ack:?}");
    let allow = seqs("allowlist.rs");
    assert!(
        allow
            .iter()
            .any(|p| p.starts_with(&strings(&["booking_post", "setting"]))),
        "(b) missing: {allow:?}"
    );
    let ask = seqs("ask_answer.rs");
    let d = strings(&["booking_post", "trade", "ask", "outbox", "ledger_head"]);
    assert!(ask.contains(&d), "(d) missing: {ask:?}");
}

#[test]
fn booking_post_lock_order_lint_fails_on_wrong_order_fixture() {
    let report = fixture("wrong_order.rs");
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("booking_post after trade")),
        "{:?}",
        report.errors
    );
}

#[test]
fn booking_post_lock_order_lint_does_not_join_sibling_arms() {
    let report = fixture("sibling_arms.rs");
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    assert!(report.paths.len() >= 4, "{:?}", report.paths);
}

#[test]
fn booking_post_lock_order_lint_fails_when_one_arm_is_wrong() {
    let report = fixture("one_arm_wrong.rs");
    assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
    assert!(
        report.errors[0].contains("trade after ask"),
        "{:?}",
        report.errors
    );
}

#[test]
fn booking_post_lock_order_lint_side_table_and_unknown_table() {
    let order = lock_order();
    let early = r#"fn f() {
        sqlx::query("INSERT INTO booking_alert (booking_post_id) VALUES (1)");
        sqlx::query("UPDATE booking_post SET version = 2 WHERE id = 1");
    }"#;
    let report = lint_source("inline", early, &order);
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("before the booking_post lock")),
        "{:?}",
        report.errors
    );
    let unknown = r#"fn f() { sqlx::query("UPDATE event SET at = now()"); }"#;
    let report = lint_source("inline", unknown, &order);
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("not in lock_order.txt")),
        "{:?}",
        report.errors
    );
}

#[test]
fn booking_post_lock_order_lint_rollback_to_savepoint_and_helpers() {
    let order = lock_order();
    let src = r#"
        // sqlx::query("UPDATE ledger_head SET last_seq = 0") in a comment is ignored
        fn f(ok: bool) {
            sqlx::query("SELECT id FROM booking_post WHERE id = $1 FOR NO KEY UPDATE");
            sqlx::query("SAVEPOINT post_trade");
            sqlx::query("INSERT INTO trade (id) VALUES (1)");
            match ok {
                true => { helper(); }
                false => {
                    sqlx::query("ROLLBACK TO SAVEPOINT post_trade");
                    sqlx::query("UPDATE booking_post SET state = 'ACKED' WHERE id = $1");
                    return;
                }
            }
            sqlx::query("UPDATE ledger_head SET last_seq = 1");
        }
        fn helper() { sqlx::query("INSERT INTO allocation (id) VALUES (1)"); }
    "#;
    let report = lint_source("inline", src, &order);
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let seqs: Vec<Vec<String>> = report
        .paths
        .iter()
        .filter(|p| p.func == "f")
        .map(FnPath::tables)
        .collect();
    assert!(
        seqs.contains(&strings(&[
            "booking_post",
            "trade",
            "allocation",
            "ledger_head"
        ])),
        "{seqs:?}"
    );
    assert!(seqs.contains(&strings(&["booking_post"])), "{seqs:?}");
    let no_rollback = src.replace(r#"sqlx::query("ROLLBACK TO SAVEPOINT post_trade");"#, "");
    let report = lint_source("inline", &no_rollback, &order);
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("booking_post after trade")),
        "{:?}",
        report.errors
    );
}

/// `toolaah-do/src/pg/store.rs`, the DO target's file.
fn do_store_file() -> PathBuf {
    manifest_dir().join("../toolaah-do/src/pg/store.rs")
}

/// `toolaah-docs/src/invoice/txn.rs`, the invoice target's file.
fn invoice_txn_file() -> PathBuf {
    manifest_dir().join("../toolaah-docs/src/invoice/txn.rs")
}

/// [`FnPath::tables`] of every path of `func`.
fn tables_of(report: &Report, func: &str) -> Vec<Vec<String>> {
    report
        .paths
        .iter()
        .filter(|p| p.func == func)
        .map(FnPath::tables)
        .collect()
}

/// The `fn` names declared in `trait <name> { .. }` of `src`.
fn trait_fns(src: &str, name: &str) -> Vec<String> {
    let t = tokenize(src);
    let at = t
        .windows(2)
        .position(|w| {
            w[0].tok == Tok::Ident("trait".to_owned()) && w[1].tok == Tok::Ident(name.to_owned())
        })
        .unwrap_or_else(|| panic!("no trait {name}"));
    let open = (at..t.len())
        .find(|&i| t[i].tok == Tok::Punct("{".to_owned()))
        .unwrap();
    let mut depth = 0;
    let mut out = Vec::new();
    for i in open..t.len() {
        match &t[i].tok {
            Tok::Punct(p) if p == "{" => depth += 1,
            Tok::Punct(p) if p == "}" => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Tok::Ident(f) if f == "fn" => {
                if let Some(T {
                    tok: Tok::Ident(n), ..
                }) = t.get(i + 1)
                {
                    out.push(n.clone());
                }
            }
            _ => {}
        }
    }
    out
}

/// Methods of `InvoiceStore` and `InvoiceAdjust` that `target`'s method map lacks.
fn unmapped_invoice_methods(target: &Target) -> Vec<String> {
    let path = manifest_dir().join("../toolaah-docs/src/invoice/store.rs");
    let src = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let fns: Vec<String> = ["InvoiceStore", "InvoiceAdjust"]
        .iter()
        .flat_map(|t| trait_fns(&src, t))
        .collect();
    assert!(fns.len() >= 22, "trait methods: {fns:?}");
    fns.into_iter()
        .filter(|f| !target.methods.iter().any(|(m, _)| m == f))
        .collect()
}

#[test]
fn booking_post_lock_order_do_target_passes_on_store() {
    let report = lint_file_as(&do_store_file(), &lock_order(), &Target::do_store());
    assert!(
        report.errors.is_empty(),
        "F8 violations:\n{}",
        report.errors.join("\n")
    );
    let pack = tables_of(&report, "pack");
    let want = strings(&["doc", "doc_version", "invoice", "series", "do_number"]);
    assert!(pack.iter().any(|p| p.starts_with(&want)), "pack: {pack:?}");
    let reissue = tables_of(&report, "reissue_do");
    let want = strings(&["doc", "doc_version", "series", "do_number"]);
    assert!(
        reissue.iter().any(|p| p.starts_with(&want)),
        "reissue_do: {reissue:?}"
    );
}

#[test]
fn booking_post_lock_order_invoice_target_passes_on_txn() {
    let report = lint_file_as(&invoice_txn_file(), &lock_order(), &Target::invoice_txn());
    assert!(
        report.errors.is_empty(),
        "F8 violations:\n{}",
        report.errors.join("\n")
    );
    let ingest = tables_of(&report, "ingest");
    for want in [
        strings(&["trade", "invoice", "invoice_bar", "ledger_head"]),
        strings(&["invoice", "invoice_bar", "ledger_head"]),
    ] {
        assert!(ingest.contains(&want), "ingest {want:?}: {ingest:?}");
    }
    // The WA confirm: the CAS UPDATEs after the token check are re-touches of the locked rows.
    let confirm = tables_of(&report, "confirm");
    let wa = strings(&[
        "msg_claim",
        "trade",
        "invoice",
        "invoice_bind_prompt",
        "invoice",
        "settlement",
        "note",
        "invoice_adjust",
        "outbox",
        "ledger_head",
    ]);
    assert!(confirm.contains(&wa), "confirm: {confirm:?}");
}

#[test]
fn booking_post_lock_order_invoice_method_map_covers_both_traits() {
    let target = Target::invoice_txn();
    let missing = unmapped_invoice_methods(&target);
    assert!(missing.is_empty(), "methods not in the map: {missing:?}");
    let mut less = target.clone();
    less.methods.retain(|(m, _)| *m != "lock_pair");
    assert_eq!(unmapped_invoice_methods(&less), ["lock_pair"]);
}

#[test]
fn booking_post_lock_order_do_fixture_pack_series_first_fails() {
    let report = fixture_as("do_pack_series_first.rs", &Target::do_store());
    assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
    assert!(
        report.errors[0].contains("invoice after series"),
        "{:?}",
        report.errors
    );
}

#[test]
fn booking_post_lock_order_do_fixture_reissue_number_first_fails() {
    let report = fixture_as("do_reissue_number_first.rs", &Target::do_store());
    assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
    assert!(
        report.errors[0].contains("series after do_number"),
        "{:?}",
        report.errors
    );
}

#[test]
fn booking_post_lock_order_do_fixture_stamp_without_update_lock_fails() {
    let report = fixture_as("do_stamp_unlocked.rs", &Target::do_store());
    assert_eq!(report.errors.len(), 1, "{:?}", report.errors);
    assert!(
        report.errors[0].contains("invoice after series"),
        "{:?}",
        report.errors
    );
}

#[test]
fn booking_post_lock_order_retouch_is_opt_in() {
    let order = lock_order();
    let src = r#"fn f() {
        sqlx::query("SELECT id FROM trade WHERE id = $1 FOR UPDATE");
        sqlx::query("INSERT INTO allocation (id) VALUES (1)");
        sqlx::query("UPDATE trade SET version = 2 WHERE id = $1");
    }"#;
    let report = lint_source("inline", src, &order);
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("trade after allocation")),
        "{:?}",
        report.errors
    );
    let report = lint_target("inline", src, &order, &Target::do_store());
    assert!(report.errors.is_empty(), "{:?}", report.errors);
}

#[test]
fn booking_post_lock_order_unresolved_const_is_an_error() {
    let src = r#"fn f() { sqlx::query(NO_SUCH_SQL); }"#;
    let report = lint_target("inline", src, &lock_order(), &Target::do_store());
    assert!(
        report
            .errors
            .iter()
            .any(|e| e.contains("unresolved SQL const NO_SUCH_SQL")),
        "{:?}",
        report.errors
    );
}

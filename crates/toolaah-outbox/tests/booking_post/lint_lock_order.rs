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

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::manifest_dir;

/// Tables outside F8, not ordered against it, written only after the `booking_post` lock.
pub const SIDE_TABLES: [&str; 1] = ["booking_alert"];

/// Most paths one fn may have before the lint gives up (and fails).
const MAX_PATHS: usize = 20_000;
/// Deepest helper inlining.
const MAX_INLINE: usize = 8;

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
    Branch(Vec<Vec<Node>>),
    Return,
}

#[derive(Clone, Debug)]
struct FnDef {
    module: Vec<String>,
    name: String,
    body: Vec<Node>,
}

struct Parser<'a> {
    t: &'a [T],
    names: HashSet<String>,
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
                Some(name)
                    if self.is_punct(i + 1, "(")
                        && self.names.contains(name)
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
        let open = self.find0(i + 1, hi, false, &Self::brace_open);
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

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Step {
    Table(String, usize),
    Mark(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct LPath {
    steps: Vec<Step>,
    done: bool,
}

enum Stmt {
    Table(String),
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

/// The table a statement locks or writes, or a savepoint marker; `None` for unmapped SQL.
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
            " FOR UPDATE",
            " FOR SHARE",
            " FOR NO KEY UPDATE",
            " FOR KEY SHARE",
        ];
        if locks.iter().any(|l| up.contains(l)) {
            return after(" FROM ").map(Stmt::Table);
        }
        return None;
    }
    if up.starts_with("UPDATE ") {
        return after("UPDATE ").map(Stmt::Table);
    }
    if up.starts_with("INSERT INTO ") {
        return after("INSERT INTO ").map(Stmt::Table);
    }
    if up.starts_with("DELETE FROM ") {
        return after("DELETE FROM ").map(Stmt::Table);
    }
    None
}

fn walk(
    fns: &[FnDef],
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
                        Some(Stmt::Table(t)) => p.steps.push(Step::Table(t, *line)),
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
                .flat_map(|arm| walk(fns, module, arm, live.clone(), depth))
                .collect(),
            Node::Call(name) => match resolve(fns, module, name) {
                Some(f) if depth < MAX_INLINE => walk(fns, &f.module, &f.body, live, depth + 1)
                    .into_iter()
                    .map(|mut p| {
                        p.done = false;
                        p
                    })
                    .collect(),
                _ => live,
            },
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

/// The same-file fn `name` seen from `module`: same module first, then the closest parent.
fn resolve<'a>(fns: &'a [FnDef], module: &[String], name: &str) -> Option<&'a FnDef> {
    (0..=module.len()).rev().find_map(|n| {
        fns.iter()
            .find(|f| f.name == name && f.module == module[..n])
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

/// Lints `src` (labelled `label`) against `order`.
pub fn lint_source(label: &str, src: &str, order: &[String]) -> Report {
    let toks = tokenize(src);
    let names = toks
        .windows(2)
        .filter_map(|w| match (&w[0].tok, &w[1].tok) {
            (Tok::Ident(f), Tok::Ident(n)) if f == "fn" => Some(n.clone()),
            _ => None,
        })
        .collect();
    let parser = Parser { t: &toks, names };
    let mut fns = Vec::new();
    parser.items(0, toks.len(), &[], &mut fns);
    let mut report = Report::default();
    for f in &fns {
        let start = vec![LPath {
            steps: Vec::new(),
            done: false,
        }];
        let mut name = f.module.join("::");
        if !name.is_empty() {
            name.push_str("::");
        }
        name.push_str(&f.name);
        for p in walk(&fns, &f.module, &f.body, start, 0) {
            let steps: Vec<(String, usize)> = p
                .steps
                .into_iter()
                .filter_map(|s| match s {
                    Step::Table(t, l) => Some((t, l)),
                    Step::Mark(_) => None,
                })
                .collect();
            report
                .errors
                .extend(check_path(&format!("{label} {name}"), &steps, order));
            report.paths.push(FnPath {
                func: name.clone(),
                steps,
            });
        }
    }
    report.errors.sort();
    report.errors.dedup();
    report
}

fn check_path(label: &str, steps: &[(String, usize)], order: &[String]) -> Vec<String> {
    let mut errors = Vec::new();
    let mut high: Option<(usize, &str, usize)> = None;
    let mut bp_locked = false;
    for (table, line) in steps {
        if SIDE_TABLES.contains(&table.as_str()) {
            if !bp_locked {
                errors.push(format!(
                    "{label}:{line}: {table} before the booking_post lock"
                ));
            }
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
    let src = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let label = path.file_name().unwrap().to_string_lossy().into_owned();
    lint_source(&label, &src, order)
}

fn fixture(name: &str) -> Report {
    lint_file(
        &manifest_dir()
            .join("tests/booking_post/fixtures")
            .join(name),
        &lock_order(),
    )
}

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn booking_post_lock_order_txt_is_read_from_contracts() {
    let order = lock_order();
    assert_eq!(order.len(), 23, "{order:?}");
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

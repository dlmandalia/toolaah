//! CR-034 holdout tests (issue #410; spec Requirements 1-3, 6-7; acceptance
//! criteria 1, 2, 5, 8). Test ids:
//!
//! - `cr034_h01_sql_matches_golden`            R1 / AC1
//! - `cr034_h02_sql_binds_only_id_and_pending` R1, R2 (nothing interpolated)
//! - `cr034_h03_binds_exact_sql_and_params`    R2 / 6a
//! - `cr034_h04_one_row_is_true`               R2 / 6b
//! - `cr034_h05_zero_rows_is_false_not_error`  R2 / 6d
//! - `cr034_h06_pending_zero_is_internal`      R2 / 6f
//! - `cr034_h07_pending_negative_is_internal`  R2 / 6f
//! - `cr034_h08_deadline_error_unchanged`      R2 / 6g
//! - `cr034_h09_other_errors_unchanged`        R2 / 6g
//! - `cr034_h10_one_statement_no_fetch`        R2 (no lock, no read, no extra write)
//! - `cr034_h11_second_settle_is_noop`         R2 / 6d (issue: idempotent second settle)
//! - `cr034_h12_extreme_values_bound_verbatim` R2 (bigint e4, no truncation)
//! - `cr034_h13_hook_called_from_nowhere_yet`  R7 / AC4 / AC5
//! - `cr034_h14_docs_say_settle_only`          R3 / AC8
//! - `cr034_h15_handover_never_writes_columns` issue Tests / 6h
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented
)]

use std::collections::VecDeque;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use async_trait::async_trait;
use toolaah_delivery::extra_short::closed_short_stamp::{
    SETTLE_CLOSED_SHORT_STAMP_SQL, stamp_settle_closed_short,
};
use toolaah_ports::{Error, ErrorCode, FieldErr, Param, Tx};
use toolaah_types::{Qty, TradeId};

const GOLDEN_SQL: &str = include_str!("../../golden/cr-034/settle_closed_short_stamp.sql");

// ---------------------------------------------------------------- harness

/// Runs a future that never waits on I/O (every double below is ready at
/// once). Fails the test if the future stays pending.
fn block_on<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let mut cx = Context::from_waker(Waker::noop());
    for _ in 0..1_000 {
        if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
            return out;
        }
    }
    panic!("hook future did not complete against a ready-only Tx double");
}

/// What the recording double saw.
#[derive(Default)]
struct Log {
    executes: Vec<(String, Vec<Param>)>,
    returned: Vec<u64>,
    fetches: u32,
    commits: u32,
}

/// `Tx` double: records every call and answers `execute` from a queue.
/// An `execute` with an empty queue is an `Internal` error, so an
/// unexpected second statement fails loudly.
struct RecTx {
    log: Arc<Mutex<Log>>,
    answers: VecDeque<Result<u64, Error>>,
}

#[async_trait]
impl Tx for RecTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        self.log.lock().unwrap().commits += 1;
        Ok(())
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        let mut log = self.log.lock().unwrap();
        log.executes.push((sql.to_string(), params.to_vec()));
        let answer = self.answers.pop_front().unwrap_or_else(|| {
            Err(Error::new(
                ErrorCode::Internal,
                "holdout RecTx: unexpected extra execute",
            ))
        });
        if let Ok(n) = answer {
            log.returned.push(n);
        }
        answer
    }

    async fn fetch_i64(
        &mut self,
        _sql: &'static str,
        _params: &[Param],
    ) -> Result<Option<i64>, Error> {
        self.log.lock().unwrap().fetches += 1;
        Err(Error::new(
            ErrorCode::Internal,
            "holdout RecTx: the stamp hook must not read",
        ))
    }
}

fn rec(answers: Vec<Result<u64, Error>>) -> (Box<dyn Tx>, Arc<Mutex<Log>>) {
    let log = Arc::new(Mutex::new(Log::default()));
    let tx: Box<dyn Tx> = Box::new(RecTx {
        log: Arc::clone(&log),
        answers: answers.into(),
    });
    (tx, log)
}

/// One `trade` row as the settle UPDATE sees it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Row {
    closed_short_at: Option<u64>,
    short_closed_qty: i64,
    version: i64,
}

/// `Tx` double with `WHERE id = $1 AND closed_short_at IS NULL` semantics
/// for the one settle statement. Any other statement is an error.
struct TradeTx {
    rows: Arc<Mutex<Vec<(i64, Row)>>>,
    clock: u64,
    returned: Arc<Mutex<Vec<u64>>>,
}

#[async_trait]
impl Tx for TradeTx {
    async fn commit(self: Box<Self>) -> Result<(), Error> {
        Ok(())
    }

    async fn execute(&mut self, sql: &'static str, params: &[Param]) -> Result<u64, Error> {
        if sql != GOLDEN_SQL.trim_end() {
            return Err(Error::new(
                ErrorCode::Internal,
                "holdout TradeTx: only the settle stamp statement is allowed",
            ));
        }
        let (Some(Param::I64(id)), Some(Param::I64(qty)), 2) =
            (params.first(), params.get(1), params.len())
        else {
            return Err(Error::new(
                ErrorCode::Internal,
                "holdout TradeTx: params must be [I64 id, I64 pending]",
            ));
        };
        self.clock += 1;
        let mut rows = self.rows.lock().unwrap();
        let mut n = 0;
        for (row_id, row) in rows.iter_mut() {
            if row_id == id && row.closed_short_at.is_none() {
                row.closed_short_at = Some(self.clock);
                row.short_closed_qty = *qty;
                row.version += 1;
                n += 1;
            }
        }
        self.returned.lock().unwrap().push(n);
        Ok(n)
    }
}

fn kg_e4(e4: i64) -> Qty {
    Qty::from_e4(e4)
}

fn assert_internal_no_statement(pending: i64) {
    let (mut tx, log) = rec(vec![Ok(1)]);
    let got = block_on(stamp_settle_closed_short(
        &mut tx,
        TradeId::new(11),
        kg_e4(pending),
    ));
    let err = got.expect_err("pending <= 0 must be refused");
    assert_eq!(err.code, ErrorCode::Internal, "pending {pending}: {err:?}");
    let log = log.lock().unwrap();
    assert!(
        log.executes.is_empty(),
        "pending {pending}: no statement may run, saw {:?}",
        log.executes
    );
    assert_eq!(log.fetches, 0);
}

// ---------------------------------------------------------------- source scan

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            rs_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// Path relative to the repo root with `/` separators (same on Windows).
fn rel(path: &Path) -> String {
    let root = repo_root();
    let stripped = path.strip_prefix(&root).unwrap_or(path);
    stripped
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

const HOOK_FILE: &str = "crates/toolaah-delivery/src/extra_short/closed_short_stamp.rs";
const HOOK_TESTS_DIR: &str = "crates/toolaah-delivery/tests/extra_short/";
// CR-055: U2.56 is the designed caller of the settle hook (LLD; ruling 2026-12-05).
const HOOK_CALLER_DIRS: [&str; 2] = [
    "crates/toolaah-delivery/src/carry_settle_ask/",
    "crates/toolaah-delivery/tests/carry_settle_ask/",
];

// ---------------------------------------------------------------- tests

#[test]
fn cr034_h01_sql_matches_golden() {
    assert_eq!(
        SETTLE_CLOSED_SHORT_STAMP_SQL,
        GOLDEN_SQL.trim_end(),
        "settle stamp SQL must be LLD txn.md §2 step 3 verbatim"
    );
}

#[test]
fn cr034_h02_sql_binds_only_id_and_pending() {
    let sql = SETTLE_CLOSED_SHORT_STAMP_SQL;
    assert!(sql.contains("WHERE id = $1"), "{sql}");
    assert!(sql.contains("short_closed_qty = $2"), "{sql}");
    assert!(sql.contains("AND closed_short_at IS NULL"), "{sql}");
    assert!(sql.contains("closed_short_at = clock_timestamp()"), "{sql}");
    assert!(sql.contains("version = version + 1"), "{sql}");
    assert!(!sql.contains("$3"), "only two bound params: {sql}");
    assert!(!sql.contains(';'), "one statement only: {sql}");
    assert!(!sql.contains('\''), "no literals interpolated: {sql}");
    assert!(
        !sql.to_ascii_uppercase().contains("FOR UPDATE"),
        "the caller holds the trade lock; the hook takes none: {sql}"
    );
}

#[test]
fn cr034_h03_binds_exact_sql_and_params() {
    let (mut tx, log) = rec(vec![Ok(1)]);
    let got = block_on(stamp_settle_closed_short(
        &mut tx,
        TradeId::new(4_201),
        kg_e4(123_450),
    ));
    assert_eq!(got, Ok(true));
    let log = log.lock().unwrap();
    assert_eq!(log.executes.len(), 1, "exactly one statement");
    let (sql, params) = &log.executes[0];
    assert_eq!(sql, GOLDEN_SQL.trim_end());
    assert_eq!(params, &vec![Param::I64(4_201), Param::I64(123_450)]);
}

#[test]
fn cr034_h04_one_row_is_true() {
    let (mut tx, _log) = rec(vec![Ok(1)]);
    let got = block_on(stamp_settle_closed_short(&mut tx, TradeId::new(1), kg_e4(1)));
    assert_eq!(got, Ok(true), "1 row updated means the stamp was written");
}

#[test]
fn cr034_h05_zero_rows_is_false_not_error() {
    let (mut tx, log) = rec(vec![Ok(0)]);
    let got = block_on(stamp_settle_closed_short(
        &mut tx,
        TradeId::new(9),
        kg_e4(50_000),
    ));
    assert_eq!(
        got,
        Ok(false),
        "already stamped is not an error in the hook; caller rolls back with 2030"
    );
    assert_eq!(log.lock().unwrap().executes.len(), 1);
}

#[test]
fn cr034_h06_pending_zero_is_internal() {
    assert_internal_no_statement(0);
}

#[test]
fn cr034_h07_pending_negative_is_internal() {
    assert_internal_no_statement(-1);
    assert_internal_no_statement(-123_450);
    assert_internal_no_statement(i64::MIN);
}

#[test]
fn cr034_h08_deadline_error_unchanged() {
    let sent = Error::new(ErrorCode::Deadline, "statement_timeout during settle");
    let (mut tx, log) = rec(vec![Err(sent.clone())]);
    let got = block_on(stamp_settle_closed_short(
        &mut tx,
        TradeId::new(3),
        kg_e4(10_000),
    ));
    assert_eq!(got, Err(sent), "execute error must pass through unchanged");
    assert_eq!(log.lock().unwrap().executes.len(), 1, "no retry");
}

#[test]
fn cr034_h09_other_errors_unchanged() {
    let mut with_field = Error::new(ErrorCode::QuorumLost, "sync standby gone");
    with_field
        .fields
        .push(FieldErr::new("trade.closed_short_at", "trg_trade_closed_short_immut"));
    let cases = [
        with_field,
        Error::new(ErrorCode::VersionStale, "stale"),
        Error::new(ErrorCode::Internal, "adapter fault"),
        Error::new(ErrorCode::Busy, "pool exhausted"),
    ];
    for sent in cases {
        let (mut tx, log) = rec(vec![Err(sent.clone())]);
        let got = block_on(stamp_settle_closed_short(
            &mut tx,
            TradeId::new(5),
            kg_e4(7),
        ));
        assert_eq!(got, Err(sent.clone()), "{sent:?} must pass through as is");
        assert_eq!(log.lock().unwrap().executes.len(), 1, "no retry on {sent:?}");
    }
}

#[test]
fn cr034_h10_one_statement_no_fetch() {
    for answer in [1_u64, 0] {
        let (mut tx, log) = rec(vec![Ok(answer), Ok(answer)]);
        let _ = block_on(stamp_settle_closed_short(
            &mut tx,
            TradeId::new(8),
            kg_e4(2_500),
        ));
        drop(tx);
        let log = log.lock().unwrap();
        assert_eq!(
            log.executes.len(),
            1,
            "rows={answer}: one UPDATE, nothing else ({:?})",
            log.executes
        );
        assert_eq!(log.fetches, 0, "rows={answer}: the hook must not read or re-lock");
        assert_eq!(log.commits, 0, "rows={answer}: the hook must not commit");
    }
}

#[test]
fn cr034_h11_second_settle_is_noop() {
    let rows = Arc::new(Mutex::new(vec![
        (21, Row::default()),
        (22, Row::default()),
    ]));
    let returned = Arc::new(Mutex::new(Vec::new()));
    let mut tx: Box<dyn Tx> = Box::new(TradeTx {
        rows: Arc::clone(&rows),
        clock: 0,
        returned: Arc::clone(&returned),
    });

    let first = block_on(stamp_settle_closed_short(&mut tx, TradeId::new(21), kg_e4(30_000)));
    assert_eq!(first, Ok(true));
    let after_first = rows.lock().unwrap()[0].1.clone();
    assert_eq!(after_first.short_closed_qty, 30_000);
    assert_eq!(after_first.version, 1);
    assert!(after_first.closed_short_at.is_some());

    // Second settle with a different re-read must not touch the row.
    let second = block_on(stamp_settle_closed_short(&mut tx, TradeId::new(21), kg_e4(99_999)));
    assert_eq!(second, Ok(false), "second settle is a no-op, reported as false");
    assert_eq!(rows.lock().unwrap()[0].1, after_first, "stamp, qty, version unchanged");
    assert_eq!(*returned.lock().unwrap(), vec![1, 0]);

    // Another trade is unaffected and still stamps once.
    let other = block_on(stamp_settle_closed_short(&mut tx, TradeId::new(22), kg_e4(1)));
    assert_eq!(other, Ok(true));
    assert_eq!(rows.lock().unwrap()[1].1.short_closed_qty, 1);
    assert_eq!(rows.lock().unwrap()[0].1, after_first);
}

#[test]
fn cr034_h12_extreme_values_bound_verbatim() {
    let (mut tx, log) = rec(vec![Ok(1), Ok(1)]);
    let a = block_on(stamp_settle_closed_short(
        &mut tx,
        TradeId::new(i64::MAX),
        kg_e4(i64::MAX),
    ));
    assert_eq!(a, Ok(true));
    let b = block_on(stamp_settle_closed_short(&mut tx, TradeId::new(0), kg_e4(1)));
    assert_eq!(b, Ok(true));
    let log = log.lock().unwrap();
    assert_eq!(
        log.executes[0].1,
        vec![Param::I64(i64::MAX), Param::I64(i64::MAX)],
        "pending binds as Qty::e4 with no scaling or rounding"
    );
    assert_eq!(log.executes[1].1, vec![Param::I64(0), Param::I64(1)]);
    assert_eq!(log.executes[0].0, log.executes[1].0, "same static SQL each call");
}

#[test]
fn cr034_h13_hook_called_from_nowhere_yet() {
    let mut files = Vec::new();
    rs_files(&repo_root().join("crates"), &mut files);
    assert!(!files.is_empty(), "crates/ not found from {}", repo_root().display());

    let mut defined = false;
    let mut stray = Vec::new();
    for file in &files {
        let text = read(file);
        let r = rel(file);
        let mentions = text.contains("stamp_settle_closed_short")
            || text.contains("SETTLE_CLOSED_SHORT_STAMP_SQL");
        if r == HOOK_FILE {
            defined = text.contains("pub async fn stamp_settle_closed_short")
                && text.contains("pub const SETTLE_CLOSED_SHORT_STAMP_SQL");
        } else if mentions
            && !r.starts_with(HOOK_TESTS_DIR)
            && !HOOK_CALLER_DIRS.iter().any(|d| r.starts_with(d))
        {
            stray.push(r);
        }
    }
    assert!(defined, "{HOOK_FILE} must define the pub const and pub async fn");
    assert!(
        stray.is_empty(),
        "settle hook is wired by U2.56 only; no caller may exist in this CR: {stray:?}"
    );
    let mod_rs = read(&repo_root().join("crates/toolaah-delivery/src/extra_short/mod.rs"));
    assert!(!mod_rs.contains("stamp_settle_closed_short"));
}

#[test]
fn cr034_h14_docs_say_settle_only() {
    let text = read(&repo_root().join(HOOK_FILE));
    let module_doc: String = text
        .lines()
        .map(str::trim_start)
        .filter(|l| l.starts_with("//!"))
        .collect::<Vec<_>>()
        .join("\n");
    let all_docs: String = text
        .lines()
        .map(str::trim_start)
        .filter(|l| l.starts_with("//!") || l.starts_with("///"))
        .collect::<Vec<_>>()
        .join("\n");

    // rustdoc block right above the new fn (attributes skipped).
    let lines: Vec<&str> = text.lines().map(str::trim_start).collect();
    let at = lines
        .iter()
        .position(|l| l.starts_with("pub async fn stamp_settle_closed_short"))
        .expect("stamp_settle_closed_short definition");
    let mut fn_doc = Vec::new();
    for l in lines[..at].iter().rev() {
        if l.starts_with("///") {
            fn_doc.push(*l);
        } else if l.starts_with("#[") {
            continue;
        } else {
            break;
        }
    }
    let fn_doc = fn_doc.join("\n");

    for needle in ["FR-159 settle", "10-delta-v053-txn.md"] {
        assert!(module_doc.contains(needle), "module doc lacks {needle:?}");
    }
    assert!(fn_doc.contains("FR-159"), "fn rustdoc lacks FR-159");
    assert!(fn_doc.contains("2030") || module_doc.contains("2030"));
    for needle in ["2030", "FR-158", "0209", "U2.57", "§2"] {
        assert!(all_docs.contains(needle), "docs lack {needle:?}");
    }
    let lower = all_docs.to_lowercase();
    assert!(lower.contains("initial short"), "docs must name the initial short");
    assert!(
        lower.contains("never") || lower.contains("not"),
        "docs must say the hook is not called from initial short / carry"
    );
}

#[test]
fn cr034_h15_handover_never_writes_columns() {
    let dir = repo_root().join("crates/toolaah-delivery/src/handover");
    let mut files = Vec::new();
    rs_files(&dir, &mut files);
    assert!(!files.is_empty(), "handover sources not found at {}", dir.display());
    let mut hits = Vec::new();
    for file in &files {
        for (i, line) in read(file).lines().enumerate() {
            let code = line.trim_start();
            if code.starts_with("//") {
                continue;
            }
            let l = code.to_ascii_lowercase();
            if l.contains("short_closed_qty")
                || l.contains("closed_short_at =")
                || l.contains("closed_short_at=")
                || l.contains("stamp_settle_closed_short")
                || l.contains("settle_closed_short_stamp_sql")
            {
                hits.push(format!("{}:{}", rel(file), i + 1));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "handover stays FOR SHARE and writes neither stamp column: {hits:?}"
    );
}

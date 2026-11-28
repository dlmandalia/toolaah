//! `Eod`: the FR-28 check as an inherent method with the `Recon::eod` signature.

use std::borrow::Cow;
use std::cmp::Ordering;

use toolaah_ports::{Error, ErrorCode, FieldErr, ReconFlag, ReconKind, WriteCtx};
use toolaah_types::Money;

use super::rows::{EodRow, EodUpload};
use super::seam::{DayStore, UploadReader};

/// Largest file accepted, as the `asset.size` check in contracts/sql/0004 (10 MB).
const MAX_FILE_BYTES: usize = 10_485_760;
/// Rs 1 in paise: a difference above this is flagged, exactly this is not (FR-28).
const RS1_PAISE: u64 = 100;

/// The EOD invoice and DO check over a file reader and a DB day store.
pub struct Eod<R: UploadReader, S: DayStore> {
    reader: R,
    store: S,
}

impl<R: UploadReader, S: DayStore> Eod<R, S> {
    /// Builds the check over `reader` and `store`.
    pub fn new(reader: R, store: S) -> Eod<R, S> {
        Eod { reader, store }
    }

    /// Checks the day's file against the DB and returns one flag per finding, in merge order.
    /// Reads only; `ctx` is not used.
    pub async fn eod(&self, _ctx: &WriteCtx, file: Vec<u8>) -> Result<Vec<ReconFlag>, Error> {
        if file.len() > MAX_FILE_BYTES {
            return Err(Error::new(ErrorCode::PayloadTooLarge, "file > 10 MB"));
        }
        if file.is_empty() {
            return Err(validation("file", "empty", "file is empty"));
        }
        let EodUpload {
            day,
            rows: mut upload,
        } = self.reader.read(&file)?;
        if upload.is_empty() {
            return Err(validation("rows", "empty", "upload has no rows"));
        }
        if let Some(i) = first_repeat(&upload) {
            return Err(validation(
                format!("rows[{i}].number"),
                "duplicate",
                "document listed twice in the upload",
            ));
        }
        let mut db = self.store.day_rows(day).await?;
        db.sort_by(by_key);
        if db
            .windows(2)
            .any(|pair| matches!(pair, [a, b] if by_key(a, b) == Ordering::Equal))
        {
            return Err(Error::new(
                ErrorCode::Internal,
                "store returned a document twice",
            ));
        }
        upload.sort_by(by_key);
        Ok(merge(db, upload))
    }
}

/// Merge order: kind (invoice first), then number byte-wise.
fn by_key(a: &EodRow, b: &EodRow) -> Ordering {
    a.kind.cmp(&b.kind).then_with(|| a.number.cmp(&b.number))
}

/// Index of the first row that repeats an earlier `(kind, number)`, found on a sorted view.
fn first_repeat(rows: &[EodRow]) -> Option<usize> {
    let mut view: Vec<(usize, &EodRow)> = rows.iter().enumerate().collect();
    // Stable sort: within a run of equal keys the file order stays, so `i` is the later row.
    view.sort_by(|a, b| by_key(a.1, b.1));
    view.windows(2)
        .filter_map(|pair| {
            if let [(_, a), (i, b)] = pair
                && by_key(a, b) == Ordering::Equal
            {
                Some(*i)
            } else {
                None
            }
        })
        .min()
}

/// One pass over both sorted lists.
fn merge(db: Vec<EodRow>, upload: Vec<EodRow>) -> Vec<ReconFlag> {
    let mut flags = Vec::new();
    let mut db = db.into_iter();
    let mut up = upload.into_iter();
    let (mut d, mut u) = (db.next(), up.next());
    loop {
        match (d.take(), u.take()) {
            (Some(dr), Some(ur)) => match by_key(&dr, &ur) {
                Ordering::Less => {
                    flags.push(missing(&dr));
                    (d, u) = (db.next(), Some(ur));
                }
                Ordering::Greater => {
                    flags.push(extra(&ur));
                    (d, u) = (Some(dr), up.next());
                }
                Ordering::Equal => {
                    compare(&dr, &ur, &mut flags);
                    (d, u) = (db.next(), up.next());
                }
            },
            (Some(dr), None) => {
                flags.push(missing(&dr));
                d = db.next();
            }
            (None, Some(ur)) => {
                flags.push(extra(&ur));
                u = up.next();
            }
            (None, None) => break,
        }
    }
    flags
}

fn missing(row: &EodRow) -> ReconFlag {
    flag(ReconKind::Missing, row, "missing from upload")
}

fn extra(row: &EodRow) -> ReconFlag {
    flag(ReconKind::Extra, row, "not in DB")
}

/// Pushes at most one `Altered` and then at most one `ValueDiff` for a matched pair.
fn compare(db: &EodRow, up: &EodRow, flags: &mut Vec<ReconFlag>) {
    let mut altered = Vec::new();
    if db.party != up.party {
        altered.push("party");
    }
    if db.qty != up.qty {
        altered.push("qty");
    }
    if db.date != up.date {
        altered.push("date");
    }
    if db.lines.len() != up.lines.len() {
        altered.push("lines");
    }
    if !altered.is_empty() {
        let what = format!("altered {}", altered.join(", "));
        flags.push(flag(ReconKind::Altered, db, &what));
    }

    let mut items = Vec::new();
    for (n, (d, u)) in (1usize..).zip(db.lines.iter().zip(&up.lines)) {
        if over_rs1(*d, *u) {
            items.push(format!("line {n} {} -> {}", rupees(*d), rupees(*u)));
        }
    }
    if over_rs1(db.total, up.total) {
        items.push(format!(
            "total {} -> {}",
            rupees(db.total),
            rupees(up.total)
        ));
    }
    if !items.is_empty() {
        let what = format!("value diff {}", items.join("; "));
        flags.push(flag(ReconKind::ValueDiff, db, &what));
    }
}

/// The Rs 1 rule on integer paise; `abs_diff` cannot overflow.
fn over_rs1(db: Money, up: Money) -> bool {
    db.paise().abs_diff(up.paise()) > RS1_PAISE
}

/// Rupees with two decimals and a leading `-` when negative, e.g. `-0.50`.
fn rupees(m: Money) -> String {
    let paise = m.paise();
    let sign = if paise < 0 { "-" } else { "" };
    let mag = paise.unsigned_abs();
    format!("{sign}{}.{:02}", mag / 100, mag % 100)
}

fn flag(kind: ReconKind, row: &EodRow, what: &str) -> ReconFlag {
    ReconFlag::new(kind, format!("{} {}: {what}", row.kind.label(), row.number))
}

fn validation(
    path: impl Into<Cow<'static, str>>,
    rule: &'static str,
    detail: &'static str,
) -> Error {
    let mut err = Error::new(ErrorCode::Validation, detail);
    err.fields.push(FieldErr::new(path, rule));
    err
}

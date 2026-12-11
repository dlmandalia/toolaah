//! U2.16 M27 sheet import dry run (04-lld/02-w2-ops.md §1; 02-prd FR-41, FR-87).
//!
//! `sheet_dry_run --config <site toml> --input <export csv> [--out <report csv>]` reads a sheet
//! export, maps each row to an `import::SheetRow`, parses it, and validates it in batches of at
//! most `import::BATCH_MAX` through `DryRunTxn`, which is rolled back after every batch. Nothing
//! is ever written to the database. The report is a GC-10 CSV (`booking id,field,sheet,
//! db-would-be,reason`), on stdout unless `--out` is given. A bad row becomes one 1001/1002/2002
//! line and the run goes on; old-sheet excess is a note line only, with no money effect (FR-87).
//!
//! Exit codes: 0 the run reached the end of the input (rejected rows included), 2 usage or I/O
//! error or a record over `MAX_RECORD_BYTES`, 3 DB validation unavailable. This build has no DB
//! driver and no M05/M09 crates, so validation is always unavailable (evidence/U2.16/defects.md).
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::collections::HashSet;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use toolaah_ports::ErrorCode;
use toolaah_sheet::import::{BATCH_MAX, SheetRow};
use toolaah_types::{Money, Qty, value_at_rate};

const USAGE: &str = "sheet_dry_run --config <site toml> --input <export csv> [--out <report csv>]";

/// GC-10 report header (07-test-plan.md line 159, 02-w2-ops.md §1).
const HEADER: &str = "booking id,field,sheet,db-would-be,reason";

/// FR-87 reason prefix for old-sheet excess.
const NOTE: &str = "note: old-sheet excess, no money effect";

/// Export columns, named as the `SheetRow` fields.
const COLUMNS: [&str; 10] = [
    "row_key",
    "booking_ref",
    "legal_entity",
    "party",
    "commodity",
    "side",
    "qty",
    "rate",
    "date",
    "old_excess",
];

/// Fields compared between the sheet and the DB, in report order.
const COMPARED: [&str; 7] = [
    "legal_entity",
    "party",
    "commodity",
    "side",
    "qty",
    "rate",
    "date",
];

/// One unit of the commodity at 1e-4: rates are per unit.
const UNIT: Qty = Qty::from_e4(10_000);

/// Largest export record, in raw bytes with its line terminators, the reader accepts. A batch of
/// `BATCH_MAX` (500) records of 4 KiB is 2 MiB per copy, inside the 32 MB M27 budget
/// (04-lld/02-w2-ops.md §1); real rows run to about 100 bytes.
const MAX_RECORD_BYTES: usize = 4096;

const UNAVAILABLE: &str = "DB validation unavailable in this build: toolaah-sheet has no Postgres \
                           or M05/M09 dependencies (see evidence/U2.16/defects.md)";

/// A row the DB side refused, or that failed parsing in the dry run.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RowError {
    code: ErrorCode,
    /// The `SheetRow` field at fault, or `row` for the whole row.
    field: &'static str,
    detail: String,
}

/// Per-batch read-only transaction: the only place the dry run may touch the DB or a port.
/// It has no way to keep its work; the pipeline ends every batch with `rollback`.
trait DryRunTxn {
    /// Opens the batch's transaction and validates `rows` through the M05/M09 impls. Returns, per
    /// row and in order, the row as the DB would hold it, or the row's error.
    fn validate(&mut self, rows: &[SheetRow]) -> Result<Vec<Result<SheetRow, RowError>>, String>;

    /// Discards everything the batch's transaction did.
    fn rollback(&mut self);
}

/// The `DryRunTxn` of this build: toolaah-sheet has no Postgres driver and no M05/M09 crates yet
/// (evidence/U2.16/defects.md), so every batch fails before any DB access.
struct Unavailable;

impl DryRunTxn for Unavailable {
    fn validate(&mut self, _rows: &[SheetRow]) -> Result<Vec<Result<SheetRow, RowError>>, String> {
        Err(UNAVAILABLE.to_owned())
    }

    fn rollback(&mut self) {}
}

/// Counts for one completed run.
#[derive(Debug, PartialEq, Eq)]
struct Summary {
    rows: usize,
    batches: usize,
    rejected: usize,
    notes: usize,
    /// Value of the accepted bookings; old-sheet excess adds nothing (FR-87).
    money: Money,
}

#[derive(Debug)]
enum RunError {
    /// Bad export layout or an unreadable input (exit 2).
    Input(String),
    /// Reading the export or writing the report failed (exit 2).
    Io(io::Error),
    /// DB validation failed or is unavailable (exit 3).
    Db(String),
}

impl From<io::Error> for RunError {
    fn from(e: io::Error) -> RunError {
        RunError::Io(e)
    }
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunError::Input(msg) | RunError::Db(msg) => f.write_str(msg),
            RunError::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

/// The process exit status for a run's result.
fn exit_code(result: &Result<Summary, RunError>) -> u8 {
    match result {
        Ok(_) => 0,
        Err(RunError::Input(_) | RunError::Io(_)) => 2,
        Err(RunError::Db(_)) => 3,
    }
}

/// Where each export column sits in a record.
struct Layout {
    width: usize,
    at: [usize; COLUMNS.len()],
}

/// One export row of a batch, in input order.
enum Slot {
    Rejected(SheetRow, RowError),
    NoteOnly(SheetRow),
    /// Index into the batch's checked rows, and the booking's value.
    Booking(usize, Money),
}

/// Reads the export, validates it batch by batch through `txn` and writes the report to `out`.
/// Every batch, including the single empty batch of an export with no rows, is validated once
/// and rolled back once. The header is written after the first batch validates.
fn run<R: BufRead, W: Write, T: DryRunTxn>(
    mut input: R,
    mut out: W,
    txn: &mut T,
) -> Result<Summary, RunError> {
    let mut text = String::new();
    let mut cells = Vec::new();
    if !read_record(&mut input, &mut text, &mut cells, 1)? {
        return Err(RunError::Input(
            "input is empty: expected a header row".to_owned(),
        ));
    }
    let layout = layout(&cells)?;
    let mut summary = Summary {
        rows: 0,
        batches: 0,
        rejected: 0,
        notes: 0,
        money: Money::from_paise(0),
    };
    let mut seen = HashSet::new();
    let mut slots = Vec::with_capacity(BATCH_MAX);
    let mut checks = Vec::with_capacity(BATCH_MAX);
    loop {
        slots.clear();
        checks.clear();
        let mut more = true;
        while slots.len() < BATCH_MAX {
            // The header is record 1, so data record n is sheet row n (`T!2` is the first).
            if !read_record(&mut input, &mut text, &mut cells, summary.rows + 2)? {
                more = false;
                break;
            }
            summary.rows += 1;
            slots.push(classify(&cells, &layout, &mut seen, &mut checks));
        }
        if slots.is_empty() && summary.batches > 0 {
            break;
        }
        summary.batches += 1;
        let outcomes = txn.validate(&checks);
        txn.rollback();
        let outcomes = outcomes.map_err(RunError::Db)?;
        if outcomes.len() != checks.len() {
            return Err(RunError::Db(format!(
                "DB validation returned {} results for {} rows",
                outcomes.len(),
                checks.len()
            )));
        }
        if summary.batches == 1 {
            writeln!(out, "{HEADER}")?;
        }
        for slot in &slots {
            report(&mut out, slot, &checks, &outcomes, &mut summary)?;
        }
        if !more {
            break;
        }
    }
    out.flush()?;
    Ok(summary)
}

/// Writes the report lines for one row and counts it.
fn report<W: Write>(
    out: &mut W,
    slot: &Slot,
    checks: &[SheetRow],
    outcomes: &[Result<SheetRow, RowError>],
    summary: &mut Summary,
) -> Result<(), RunError> {
    match slot {
        Slot::Rejected(row, err) => {
            summary.rejected += 1;
            write_rejected(out, row, err)?;
        }
        Slot::NoteOnly(row) => {
            summary.notes += 1;
            write_note(out, row)?;
        }
        Slot::Booking(i, value) => {
            let (Some(row), Some(outcome)) = (checks.get(*i), outcomes.get(*i)) else {
                return Err(RunError::Db("DB validation lost a row".to_owned()));
            };
            match outcome {
                Err(err) => {
                    summary.rejected += 1;
                    write_rejected(out, row, err)?;
                }
                Ok(db) => {
                    for name in COMPARED {
                        let (sheet, would_be) = (field(row, name), field(db, name));
                        if sheet != would_be {
                            write_line(out, [booking_id(row), name, sheet, would_be, "differs"])?;
                        }
                    }
                    if !field(row, "old_excess").is_empty() {
                        summary.notes += 1;
                        write_note(out, row)?;
                    }
                    summary.money = summary.money.checked_add(*value).map_err(|_| {
                        RunError::Input("the money total is out of range".to_owned())
                    })?;
                }
            }
        }
    }
    Ok(())
}

/// Maps one record to a `SheetRow`, checks for a repeated booking ref and parses it. Parsed
/// bookings are queued in `checks` for DB validation.
fn classify(
    cells: &[String],
    layout: &Layout,
    seen: &mut HashSet<String>,
    checks: &mut Vec<SheetRow>,
) -> Slot {
    let mut row = SheetRow::default();
    for (name, at) in COLUMNS.iter().zip(layout.at) {
        if let (Some(slot), Some(cell)) = (field_mut(&mut row, name), cells.get(at)) {
            slot.clone_from(cell);
        }
    }
    if cells.len() != layout.width {
        let detail = format!("row has {} cells, header has {}", cells.len(), layout.width);
        return Slot::Rejected(row, invalid("row", detail));
    }
    let booking = row.booking_ref.trim();
    if !booking.is_empty() && seen.replace(booking.to_owned()).is_some() {
        let err = RowError {
            code: ErrorCode::DuplicateHeld,
            field: "booking_ref",
            detail: "booking_ref repeats an earlier row".to_owned(),
        };
        return Slot::Rejected(row, err);
    }
    match parse(&row) {
        Err(err) => Slot::Rejected(row, err),
        Ok(None) => Slot::NoteOnly(row),
        Ok(Some(value)) => {
            checks.push(row);
            Slot::Booking(checks.len() - 1, value)
        }
    }
}

/// Minimal row parse (to switch to `import::` when U1.68 exposes it; evidence/U2.16/defects.md).
/// Returns the booking's value at its rate, or `None` for a note-only row.
fn parse(row: &SheetRow) -> Result<Option<Money>, RowError> {
    required(row, "row_key")?;
    let booking = !field(row, "booking_ref").is_empty();
    if !booking && field(row, "old_excess").is_empty() {
        return Err(invalid(
            "booking_ref",
            "booking_ref or old_excess is required",
        ));
    }
    required(row, "legal_entity")?;
    required(row, "commodity")?;
    if !booking {
        return Ok(None);
    }
    required(row, "party")?;
    let side = field(row, "side");
    if !side.eq_ignore_ascii_case("buy") && !side.eq_ignore_ascii_case("sell") {
        return Err(invalid("side", "side must be buy or sell"));
    }
    let qty =
        decimal(field(row, "qty"), 4).map_err(|rule| invalid("qty", format!("qty {rule}")))?;
    if qty == 0 {
        return Err(invalid("qty", "qty must be positive"));
    }
    let rate =
        decimal(field(row, "rate"), 2).map_err(|rule| invalid("rate", format!("rate {rule}")))?;
    if !is_date(field(row, "date")) {
        return Err(invalid("date", "date must be a calendar date YYYY-MM-DD"));
    }
    value_at_rate(Qty::from_e4(qty), Money::from_paise(rate), UNIT)
        .and_then(|v| v.round_rupee())
        .map(Some)
        .map_err(|_| invalid("rate", "qty x rate is out of range"))
}

fn required(row: &SheetRow, name: &'static str) -> Result<(), RowError> {
    if field(row, name).is_empty() {
        return Err(invalid(name, format!("{name} must not be empty")));
    }
    Ok(())
}

fn invalid(field: &'static str, detail: impl Into<String>) -> RowError {
    RowError {
        code: ErrorCode::Validation,
        field,
        detail: detail.into(),
    }
}

/// A non-negative decimal with at most `dp` fraction digits, scaled by 10^dp.
fn decimal(value: &str, dp: usize) -> Result<i64, &'static str> {
    let (int, frac) = value.split_once('.').unwrap_or((value, ""));
    if int.is_empty()
        || (value.contains('.') && frac.is_empty())
        || frac.len() > dp
        || !int.chars().chain(frac.chars()).all(|c| c.is_ascii_digit())
    {
        return Err("must be a plain decimal number");
    }
    format!("{int}{frac:0<dp$}")
        .parse()
        .map_err(|_| "is out of range")
}

/// `YYYY-MM-DD` with month 1-12 and day 1-31.
fn is_date(value: &str) -> bool {
    let mut parts = value.split('-');
    let (Some(y), Some(m), Some(d), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let digits = |s: &str, n: usize| s.len() == n && s.chars().all(|c| c.is_ascii_digit());
    digits(y, 4)
        && digits(m, 2)
        && digits(d, 2)
        && matches!(m.parse::<u8>(), Ok(1..=12))
        && matches!(d.parse::<u8>(), Ok(1..=31))
}

/// Finds every `COLUMNS` entry in the export header.
fn layout(header: &[String]) -> Result<Layout, RunError> {
    let mut at = [0; COLUMNS.len()];
    for (slot, name) in at.iter_mut().zip(COLUMNS) {
        *slot = header
            .iter()
            .position(|cell| cell.trim_start_matches('\u{feff}').trim() == name)
            .ok_or_else(|| RunError::Input(format!("input header has no `{name}` column")))?;
    }
    Ok(Layout {
        width: header.len(),
        at,
    })
}

/// The trimmed value of the `SheetRow` field `name`.
fn field<'a>(row: &'a SheetRow, name: &str) -> &'a str {
    match name {
        "row_key" => &row.row_key,
        "booking_ref" => &row.booking_ref,
        "legal_entity" => &row.legal_entity,
        "party" => &row.party,
        "commodity" => &row.commodity,
        "side" => &row.side,
        "qty" => &row.qty,
        "rate" => &row.rate,
        "date" => &row.date,
        "old_excess" => &row.old_excess,
        _ => "",
    }
    .trim()
}

fn field_mut<'a>(row: &'a mut SheetRow, name: &str) -> Option<&'a mut String> {
    match name {
        "row_key" => Some(&mut row.row_key),
        "booking_ref" => Some(&mut row.booking_ref),
        "legal_entity" => Some(&mut row.legal_entity),
        "party" => Some(&mut row.party),
        "commodity" => Some(&mut row.commodity),
        "side" => Some(&mut row.side),
        "qty" => Some(&mut row.qty),
        "rate" => Some(&mut row.rate),
        "date" => Some(&mut row.date),
        "old_excess" => Some(&mut row.old_excess),
        _ => None,
    }
}

/// The report's booking id: the booking ref, or the row key on a note-only row.
fn booking_id(row: &SheetRow) -> &str {
    match field(row, "booking_ref") {
        "" => field(row, "row_key"),
        booking => booking,
    }
}

fn write_rejected<W: Write>(out: &mut W, row: &SheetRow, err: &RowError) -> io::Result<()> {
    let reason = format!("{} {}: {}", err.code.num(), err.code.as_str(), err.detail);
    write_line(
        out,
        [
            booking_id(row),
            err.field,
            field(row, err.field),
            "",
            &reason,
        ],
    )
}

/// FR-87: the note text only; no money column, no money effect.
fn write_note<W: Write>(out: &mut W, row: &SheetRow) -> io::Result<()> {
    let text = field(row, "old_excess");
    write_line(out, [booking_id(row), "old_excess", text, text, NOTE])
}

/// One report line, each cell quoted per RFC 4180 when it holds a comma, quote, CR or LF.
fn write_line<W: Write>(out: &mut W, cells: [&str; 5]) -> io::Result<()> {
    for (i, cell) in cells.iter().enumerate() {
        if i > 0 {
            out.write_all(b",")?;
        }
        if cell.contains([',', '"', '\r', '\n']) {
            write!(out, "\"{}\"", cell.replace('"', "\"\""))?;
        } else {
            out.write_all(cell.as_bytes())?;
        }
    }
    out.write_all(b"\n")
}

/// Reads one RFC 4180 record into `cells`, reusing `text` and `cells`. A quoted cell may span
/// lines. Returns `false` at the end of the input. A record over `MAX_RECORD_BYTES` (raw bytes,
/// line terminators included) is an input error naming `record`; the reader stops after at most
/// `MAX_RECORD_BYTES + 1` bytes of it.
fn read_record<R: BufRead>(
    input: &mut R,
    text: &mut String,
    cells: &mut Vec<String>,
    record: usize,
) -> Result<bool, RunError> {
    let mut bytes = std::mem::take(text).into_bytes();
    bytes.clear();
    loop {
        let room = MAX_RECORD_BYTES + 1 - bytes.len();
        let read = input
            .by_ref()
            .take(room as u64)
            .read_until(b'\n', &mut bytes)?;
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(RunError::Input(format!(
                "record {record} is over the {MAX_RECORD_BYTES}-byte record limit"
            )));
        }
        if read == 0 || bytes.iter().filter(|&&b| b == b'"').count() % 2 == 0 {
            break;
        }
    }
    if bytes.is_empty() {
        return Ok(false);
    }
    *text = String::from_utf8(bytes).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "stream did not contain valid UTF-8",
        )
    })?;
    let record = text.strip_suffix('\n').unwrap_or(text);
    let record = record.strip_suffix('\r').unwrap_or(record);
    cells.clear();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = record.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            ',' if !quoted => cells.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    cells.push(cell);
    Ok(true)
}

/// Report file opened on the first write, so a run that fails before the header leaves no file.
struct LazyFile<'a> {
    path: &'a Path,
    file: Option<BufWriter<File>>,
}

impl LazyFile<'_> {
    fn file(&mut self) -> io::Result<&mut BufWriter<File>> {
        if self.file.is_none() {
            // fs::write makes (or empties) the file; it is then opened for the report.
            fs::write(self.path, b"")?;
            self.file = Some(BufWriter::new(
                OpenOptions::new().write(true).open(self.path)?,
            ));
        }
        self.file
            .as_mut()
            .ok_or_else(|| io::Error::other("report file is not open"))
    }
}

impl Write for LazyFile<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.file()?.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        match &mut self.file {
            Some(file) => file.flush(),
            None => Ok(()),
        }
    }
}

struct Args {
    config: PathBuf,
    input: PathBuf,
    out: Option<PathBuf>,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let (mut config, mut input, mut out) = (None, None, None);
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--config" => &mut config,
            "--input" => &mut input,
            "--out" => &mut out,
            _ => return Err(format!("unknown argument `{flag}`; usage: {USAGE}")),
        };
        let Some(value) = args.next() else {
            return Err(format!("{flag} needs a value; usage: {USAGE}"));
        };
        if slot.replace(PathBuf::from(value)).is_some() {
            return Err(format!("{flag} is given twice; usage: {USAGE}"));
        }
    }
    Ok(Args {
        config: config.ok_or_else(|| format!("missing --config; usage: {USAGE}"))?,
        input: input.ok_or_else(|| format!("missing --input; usage: {USAGE}"))?,
        out,
    })
}

/// Checks the arguments and files, then runs the dry run. Errors carry the exit code.
fn start(args: impl Iterator<Item = String>) -> Result<Summary, (u8, String)> {
    let args = parse_args(args).map_err(|msg| (2, msg))?;
    // Read now so a bad path fails with 2; the DB-backed `DryRunTxn` will take `db.url` from it.
    fs::read_to_string(&args.config).map_err(|e| {
        (
            2,
            format!("cannot read config {}: {e}", args.config.display()),
        )
    })?;
    let input = File::open(&args.input).map(BufReader::new).map_err(|e| {
        (
            2,
            format!("cannot read input {}: {e}", args.input.display()),
        )
    })?;
    let mut txn = Unavailable;
    let result = match &args.out {
        Some(path) => run(input, LazyFile { path, file: None }, &mut txn),
        None => run(input, BufWriter::new(io::stdout().lock()), &mut txn),
    };
    let code = exit_code(&result);
    result.map_err(|e| (code, e.to_string()))
}

fn main() -> ExitCode {
    match start(std::env::args().skip(1)) {
        Ok(s) => {
            eprintln!(
                "sheet_dry_run: {} rows, {} batches, {} rejected, {} notes, booking value {} paise; \
                 no DB writes",
                s.rows,
                s.batches,
                s.rejected,
                s.notes,
                s.money.paise()
            );
            ExitCode::SUCCESS
        }
        Err((code, msg)) => {
            eprintln!("sheet_dry_run: {msg}");
            ExitCode::from(code)
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    const EXPORT_HEADER: &str =
        "row_key,booking_ref,legal_entity,party,commodity,side,qty,rate,date,old_excess\n";

    /// In-test `DryRunTxn`: echoes each row as the DB would hold it unless `db` overrides it by
    /// booking ref, and counts every call. `DryRunTxn` has no write method, so `writes` can only
    /// move if one is ever added.
    #[derive(Default)]
    struct Fake {
        db: HashMap<String, Result<SheetRow, RowError>>,
        validates: usize,
        rollbacks: usize,
        batch_sizes: Vec<usize>,
        writes: usize,
    }

    impl DryRunTxn for Fake {
        fn validate(
            &mut self,
            rows: &[SheetRow],
        ) -> Result<Vec<Result<SheetRow, RowError>>, String> {
            self.validates += 1;
            self.batch_sizes.push(rows.len());
            Ok(rows
                .iter()
                .map(|r| {
                    self.db
                        .get(r.booking_ref.trim())
                        .cloned()
                        .unwrap_or_else(|| Ok(r.clone()))
                })
                .collect())
        }

        fn rollback(&mut self) {
            self.rollbacks += 1;
        }
    }

    fn line(key: &str, booking: &str, party: &str, qty: &str, rate: &str, excess: &str) -> String {
        format!("{key},{booking},Toolaah Ltd,{party},Gold,buy,{qty},{rate},2026-04-01,{excess}\n")
    }

    fn row(booking: &str, party: &str, qty: &str, rate: &str) -> SheetRow {
        SheetRow {
            row_key: String::new(),
            booking_ref: booking.to_owned(),
            legal_entity: "Toolaah Ltd".to_owned(),
            party: party.to_owned(),
            commodity: "Gold".to_owned(),
            side: "buy".to_owned(),
            qty: qty.to_owned(),
            rate: rate.to_owned(),
            date: "2026-04-01".to_owned(),
            old_excess: String::new(),
        }
    }

    fn dry_run(export: &str, fake: &mut Fake) -> (Result<Summary, RunError>, String) {
        let mut out = Vec::new();
        let result = run(export.as_bytes(), &mut out, fake);
        (result, String::from_utf8(out).unwrap())
    }

    #[test]
    fn at_fr_41_a() {
        let export = [
            EXPORT_HEADER.to_owned(),
            line("T!2", "B1", "Shah", "10", "500.00", ""),
            line("T!3", "B2", "Mehta", "5", "100.00", ""),
            line("T!4", "B3", "Shah", "abc", "100", ""),
            line("T!5", "B4", "Patel", "2", "100", ""),
            line("T!6", "B1", "Shah", "1", "1", ""),
            line("T!7", "B5", "Shah", "1", "1", ""),
        ]
        .concat();
        let mut fake = Fake::default();
        fake.db.insert(
            "B2".to_owned(),
            Ok(row("B2", "Mehta & Sons", "5", "100.00")),
        );
        fake.db.insert(
            "B4".to_owned(),
            Err(RowError {
                code: ErrorCode::Ambiguous,
                field: "party",
                detail: "party matches 2 parties".to_owned(),
            }),
        );

        let (result, report) = dry_run(&export, &mut fake);

        assert_eq!(
            report,
            "booking id,field,sheet,db-would-be,reason\n\
             B2,party,Mehta,Mehta & Sons,differs\n\
             B3,qty,abc,,1001 VALIDATION: qty must be a plain decimal number\n\
             B4,party,Patel,,1002 AMBIGUOUS: party matches 2 parties\n\
             B1,booking_ref,B1,,2002 DUPLICATE_HELD: booking_ref repeats an earlier row\n"
        );
        assert_eq!(exit_code(&result), 0);
        let summary = result.unwrap();
        assert_eq!(summary.rows, 6);
        assert_eq!(summary.rejected, 3);
        assert_eq!(summary.batches, 1);
        assert_eq!(fake.validates, summary.batches);
        assert_eq!(fake.rollbacks, summary.batches);
        assert_eq!(fake.writes, 0);
        // B1 10 x 500.00 + B2 5 x 100.00 + B5 1 x 1; rejected rows add nothing.
        assert_eq!(summary.money, Money::from_paise(550_100));
    }

    #[test]
    fn at_fr_87_a() {
        let export = [
            EXPORT_HEADER.to_owned(),
            "N!2,,Toolaah Ltd,,Gold,,,,,12.5 kg\n".to_owned(),
            line("T!3", "B1", "Shah", "2", "100.00", "3.25"),
        ]
        .concat();
        let mut fake = Fake::default();

        let (result, report) = dry_run(&export, &mut fake);

        assert_eq!(
            report,
            "booking id,field,sheet,db-would-be,reason\n\
             N!2,old_excess,12.5 kg,12.5 kg,\"note: old-sheet excess, no money effect\"\n\
             B1,old_excess,3.25,3.25,\"note: old-sheet excess, no money effect\"\n"
        );
        let summary = result.unwrap();
        assert_eq!(summary.notes, 2);
        assert_eq!(summary.rejected, 0);
        // Only B1's booking value (2 x 100.00): the excess adds 0 money.
        assert_eq!(summary.money, Money::from_paise(20_000));
        assert_eq!(fake.rollbacks, summary.batches);
        assert_eq!(fake.writes, 0);
    }

    #[test]
    fn sheet_import_dry_run_smoke() {
        let mut export = String::from(EXPORT_HEADER);
        for i in 1..=1201 {
            let party = if i == 600 {
                "\"Shah, \"\"A\"\" Traders\""
            } else {
                "Shah"
            };
            export.push_str(&line(
                &format!("T!{i}"),
                &format!("B{i}"),
                party,
                "1",
                "10",
                "",
            ));
        }
        let mut fake = Fake::default();
        fake.db.insert(
            "B600".to_owned(),
            Ok(row("B600", "Shah Traders", "1", "10")),
        );

        let (result, report) = dry_run(&export, &mut fake);

        let lines: Vec<&str> = report.lines().collect();
        assert_eq!(
            lines.first(),
            Some(&"booking id,field,sheet,db-would-be,reason")
        );
        assert_eq!(
            lines.get(1),
            Some(&"B600,party,\"Shah, \"\"A\"\" Traders\",Shah Traders,differs")
        );
        assert_eq!(lines.len(), 2);
        assert_eq!(fake.batch_sizes, vec![500, 500, 201]);
        assert_eq!(exit_code(&result), 0);
        let summary = result.unwrap();
        assert_eq!(summary.rows, 1201);
        assert_eq!(summary.batches, 3);
        assert_eq!(fake.rollbacks, 3);
        assert_eq!(fake.writes, 0);
    }

    /// Asserts an oversize `RunError::Input` naming `record` and the limit, with exit code 2.
    fn assert_oversize(result: &Result<Summary, RunError>, record: usize) {
        assert_eq!(exit_code(result), 2);
        match result {
            Err(RunError::Input(msg)) => assert_eq!(
                msg,
                &format!("record {record} is over the {MAX_RECORD_BYTES}-byte record limit")
            ),
            other => panic!("expected an oversize input error, got {other:?}"),
        }
    }

    #[test]
    fn oversize_single_line_record_exits_2() {
        let mut export = String::from(EXPORT_HEADER);
        export.push_str(&line("T!2", "B1", "Shah", "1", "10", ""));
        export.push_str(&"x".repeat(MAX_RECORD_BYTES + 1));
        export.push_str(&line("T!4", "B3", "Shah", "1", "10", ""));
        let mut fake = Fake::default();

        let (result, report) = dry_run(&export, &mut fake);

        assert_oversize(&result, 3);
        assert_eq!(fake.validates, 0);
        assert_eq!(report, "");
    }

    #[test]
    fn oversize_first_data_record_names_record_2() {
        let export = format!("{EXPORT_HEADER}{}", "x".repeat(MAX_RECORD_BYTES * 2));
        let mut fake = Fake::default();

        let (result, report) = dry_run(&export, &mut fake);

        assert_oversize(&result, 2);
        let msg = result.unwrap_err().to_string();
        assert!(msg.contains("record 2") && msg.contains("4096"), "{msg}");
        assert_eq!(report, "");
    }

    #[test]
    fn oversize_unbalanced_quote_spanning_lines_exits_2() {
        let mut export = String::from(EXPORT_HEADER);
        export.push_str("T!2,B1,Toolaah Ltd,\"Shah\n");
        for i in 3..400 {
            export.push_str(&line(
                &format!("T!{i}"),
                &format!("B{i}"),
                "Shah",
                "1",
                "10",
                "",
            ));
        }
        let mut fake = Fake::default();

        let (result, report) = dry_run(&export, &mut fake);

        assert_oversize(&result, 2);
        assert_eq!(fake.validates, 0);
        assert_eq!(report, "");
    }

    #[test]
    fn oversize_header_exits_2_with_no_report() {
        let export = format!(
            "{},{}\n{}",
            EXPORT_HEADER.trim_end(),
            "h".repeat(MAX_RECORD_BYTES),
            line("T!2", "B1", "Shah", "1", "10", "")
        );
        let mut fake = Fake::default();

        let (result, report) = dry_run(&export, &mut fake);

        assert_oversize(&result, 1);
        assert_eq!(report, "");
        assert_eq!(fake.validates, 0);
    }

    #[test]
    fn record_of_exactly_the_limit_is_accepted() {
        let short = line("T!2", "B1", "", "1", "10", "");
        let party = "p".repeat(MAX_RECORD_BYTES - short.len());
        let record = line("T!2", "B1", &party, "1", "10", "");
        assert_eq!(record.len(), MAX_RECORD_BYTES);
        let export = format!("{EXPORT_HEADER}{record}");
        let mut fake = Fake::default();
        fake.db
            .insert("B1".to_owned(), Ok(row("B1", "Shah", "1", "10")));

        let (result, report) = dry_run(&export, &mut fake);

        assert_eq!(
            report,
            format!("booking id,field,sheet,db-would-be,reason\nB1,party,{party},Shah,differs\n")
        );
        assert_eq!(exit_code(&result), 0);
        assert_eq!(result.unwrap().rows, 1);

        let (mut input, mut text, mut cells) = (record.as_bytes(), String::new(), Vec::new());
        assert!(read_record(&mut input, &mut text, &mut cells, 2).unwrap());
        assert_eq!(cells.len(), COLUMNS.len());
        assert_eq!(cells[3], party);
        assert_eq!(cells[9], "");
    }

    #[test]
    fn oversize_multibyte_record_is_not_a_utf8_error() {
        // "T!2," is 4 bytes, so the cut at MAX_RECORD_BYTES + 1 falls inside an `é`.
        let export = format!("{EXPORT_HEADER}T!2,{}\n", "é".repeat(MAX_RECORD_BYTES));
        let mut fake = Fake::default();

        let (result, report) = dry_run(&export, &mut fake);

        assert_oversize(&result, 2);
        assert_eq!(report, "");
    }

    /// Runs `read_record` over `data` and checks it stops after at most `MAX_RECORD_BYTES + 1`
    /// bytes, holding no more than that in `text`.
    fn assert_bounded_read(data: &[u8]) {
        let mut input = data;
        let (mut text, mut cells) = (String::new(), Vec::new());

        let result = read_record(&mut input, &mut text, &mut cells, 7);

        match result {
            Err(RunError::Input(msg)) => assert!(msg.contains("record 7"), "{msg}"),
            other => panic!("expected an oversize input error, got {other:?}"),
        }
        assert!(input.len() >= data.len() - (MAX_RECORD_BYTES + 1));
        assert!(text.len() <= MAX_RECORD_BYTES + 1);
    }

    #[test]
    fn oversize_read_consumes_at_most_limit_plus_one() {
        let single = vec![b'x'; 1 << 20];
        assert_bounded_read(&single);

        let mut quoted = b"T!2,\"open".to_vec();
        while quoted.len() < 1 << 20 {
            quoted.extend_from_slice(b"\nT!3,B3,Toolaah Ltd,Shah,Gold,buy,1,10,2026-04-01,");
        }
        assert_bounded_read(&quoted);
    }
}

//! The RFC 4180 record reader shared by `sheet_dry_run` (U2.16) and `sheet_import` (CR-208).
//!
//! [`read_record`] reads one record at a time with a hard [`MAX_RECORD_BYTES`] limit, and
//! [`column`] finds a header cell by name, ignoring a UTF-8 BOM and surrounding blanks.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

use std::fmt;
use std::io::{self, BufRead, Read};

/// Largest record, in raw bytes with its line terminators, the reader accepts. A batch of
/// `BATCH_MAX` (500) records of 4 KiB is 2 MiB per copy, inside the 32 MB M27 budget
/// (04-lld/02-w2-ops.md §1); real rows run to about 100 bytes.
pub const MAX_RECORD_BYTES: usize = 4096;

/// A record the reader could not return.
#[derive(Debug)]
pub enum CsvError {
    /// The record is over `MAX_RECORD_BYTES`; the text names the record number and the limit.
    Oversize(String),
    /// Reading failed or the record is not UTF-8.
    Io(io::Error),
}

impl From<io::Error> for CsvError {
    fn from(e: io::Error) -> CsvError {
        CsvError::Io(e)
    }
}

impl fmt::Display for CsvError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CsvError::Oversize(msg) => f.write_str(msg),
            CsvError::Io(e) => write!(f, "I/O error: {e}"),
        }
    }
}

/// Reads one RFC 4180 record into `cells`, reusing `text` and `cells`. A quoted cell may span
/// lines. Returns `false` at the end of the input. A record over `MAX_RECORD_BYTES` (raw bytes,
/// line terminators included) is `CsvError::Oversize` naming `record`; the reader stops after at
/// most `MAX_RECORD_BYTES + 1` bytes of it.
pub fn read_record<R: BufRead>(
    input: &mut R,
    text: &mut String,
    cells: &mut Vec<String>,
    record: usize,
) -> Result<bool, CsvError> {
    let mut bytes = std::mem::take(text).into_bytes();
    bytes.clear();
    loop {
        let room = MAX_RECORD_BYTES + 1 - bytes.len();
        let read = input
            .by_ref()
            .take(room as u64)
            .read_until(b'\n', &mut bytes)?;
        if bytes.len() > MAX_RECORD_BYTES {
            return Err(CsvError::Oversize(format!(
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

/// The index of the header cell named `name`, ignoring a leading BOM and surrounding blanks.
pub fn column(header: &[String], name: &str) -> Option<usize> {
    header
        .iter()
        .position(|cell| cell.trim_start_matches('\u{feff}').trim() == name)
}

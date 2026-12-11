//! M28 pure xlsx reader for hand-made allotment sheets (FR-112 parse step,
//! 04-lld/01-budgets-pure M28).
//!
//! [`allot_extract`] accepts exactly one layout and answers `Layout` for
//! anything it is unsure about, so the AI `allot_extract` job takes it:
//!
//! - Files over 10 MiB are `TooLarge`; unreadable workbooks are `Corrupt`.
//! - Zip bombs are `Corrupt` (CR-102 S-04). Before calamine runs, a bounded pre-scan counts
//!   the central-directory records (`PK\x01\x02` signatures in the bytes, whatever the end
//!   record claims) and streams every entry through its decompressor into a fixed buffer.
//!   More than `MAX_ZIP_ENTRIES` = 1024 entries, more than `MAX_INFLATED_BYTES` = 24 MiB
//!   inflated across all entries (inclusive; header sizes are never the bound), or a zip read
//!   error is `Corrupt`. The LLD gives no value: 10 MiB of input plus 24 MiB inflated fits the
//!   48 MB M28 working set with room left for calamine's own structures.
//! - Only the first sheet is read; other sheets are ignored. A merged region
//!   on it is `Layout`.
//! - The first non-empty row is the header. Its cells are all text and,
//!   trimmed, lower-cased and with inner whitespace collapsed, hold exactly
//!   one party label (`party`, `party name`), one bar-number label (`bar no`,
//!   `bar no.`, `bar number`, `bar #`) and one weight label (`weight`, `wt`,
//!   `net wt`, `weight (kg)`, `wt (kg)`), in any order, with empty columns
//!   allowed between them.
//! - Every later row is one bar until the end of the sheet; trailing empty
//!   rows are ignored, an empty row before more data is `Layout`. A row fills
//!   the three header columns and nothing else, with no error, boolean, date
//!   or duration cells.
//! - Party is non-empty text. Bar number is text (kept as written, leading
//!   zeros included) or a whole non-negative number, of ASCII letters,
//!   digits, `/` and `-`, starting with a letter or digit, unique in the file.
//!   Weight is kg copied exactly to `Qty` at 1e-4 with integer maths: at most
//!   4 decimals, greater than zero, no separators or exponents.
//!
//! Left to the caller: the ingest child process, the 3 s deadline and memory
//! stop (U2.02), the AI fallback on `Layout`, and bar validation (M12).

use std::collections::HashSet;
use std::io::{Cursor, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};

use calamine::{Data, Range, Reader, Xlsx, open_workbook_from_rs};
use toolaah_ports::{AllotExtract, AllotLine, IngestErr};
use toolaah_types::Qty;
use zip::ZipArchive;

/// The M28 file cap, 10 MiB inclusive (04-lld/01-budgets-pure M28).
const MAX_BYTES: usize = 10 * 1024 * 1024;
/// Inflated bytes across all entries, 24 MiB inclusive (CR-102 S-04; reasons in the module doc).
const MAX_INFLATED_BYTES: usize = 24 * 1024 * 1024;
/// Zip entries (central-directory records), 1024 inclusive (CR-102 S-04).
const MAX_ZIP_ENTRIES: usize = 1024;

const PARTY: [&str; 2] = ["party", "party name"];
const BAR: [&str; 4] = ["bar no", "bar no.", "bar number", "bar #"];
const WEIGHT: [&str; 5] = ["weight", "wt", "net wt", "weight (kg)", "wt (kg)"];

/// Reads a strict three-column allotment sheet (FR-112, schemas/allot_extract.schema.json).
pub fn allot_extract(file: &[u8]) -> Result<AllotExtract, IngestErr> {
    if file.len() > MAX_BYTES {
        return Err(IngestErr::TooLarge);
    }
    catch_unwind(AssertUnwindSafe(|| prescan(file))).map_err(|_| IngestErr::Corrupt)??;
    let range =
        catch_unwind(AssertUnwindSafe(|| first_sheet(file))).map_err(|_| IngestErr::Corrupt)??;
    let allocations =
        catch_unwind(AssertUnwindSafe(|| read_rows(&range))).map_err(|_| IngestErr::Corrupt)??;
    let mut out = AllotExtract::default();
    out.allocations = allocations;
    Ok(out)
}

/// Bounded zip-bomb pre-scan: counts the entries, then reads every entry to its end into a
/// fixed buffer; nothing inflated is kept.
fn prescan(file: &[u8]) -> Result<(), IngestErr> {
    if central_records(file) > MAX_ZIP_ENTRIES {
        return Err(IngestErr::Corrupt);
    }
    let mut archive = ZipArchive::new(Cursor::new(file)).map_err(|_| IngestErr::Corrupt)?;
    let mut total = 0;
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|_| IngestErr::Corrupt)?;
        total = drain(entry, total)?;
    }
    Ok(())
}

/// `PK\x01\x02` signatures anywhere in the bytes: at least the central-directory records
/// present, whatever the end record claims.
fn central_records(file: &[u8]) -> usize {
    file.windows(4).filter(|w| *w == b"PK\x01\x02").count()
}

/// Reads `entry` to its end into a fixed buffer and returns `total` plus its length. Reads
/// stop at cap + 1 bytes overall; passing the cap or a read error is `Corrupt`.
fn drain(mut entry: impl Read, mut total: usize) -> Result<usize, IngestErr> {
    let mut buf = [0u8; 16 * 1024];
    while total <= MAX_INFLATED_BYTES {
        let room = (MAX_INFLATED_BYTES + 1 - total).min(buf.len());
        let chunk = buf.get_mut(..room).ok_or(IngestErr::Corrupt)?;
        match entry.read(chunk).map_err(|_| IngestErr::Corrupt)? {
            0 => return Ok(total),
            n => total += n,
        }
    }
    Err(IngestErr::Corrupt)
}

/// Opens the workbook and returns the first sheet's range; merged cells are `Layout`.
fn first_sheet(file: &[u8]) -> Result<Range<Data>, IngestErr> {
    let mut book: Xlsx<_> =
        open_workbook_from_rs(Cursor::new(file)).map_err(|_| IngestErr::Corrupt)?;
    if book.sheet_names().is_empty() {
        return Err(IngestErr::Layout);
    }
    let merges = book
        .merge_cells_by_sheet_id(0)
        .map_err(|_| IngestErr::Corrupt)?;
    if !merges.is_empty() {
        return Err(IngestErr::Layout);
    }
    match book.worksheet_range_at(0) {
        Some(Ok(range)) => Ok(range),
        Some(Err(_)) => Err(IngestErr::Corrupt),
        None => Err(IngestErr::Layout),
    }
}

/// Column positions of the three labels in the header row.
struct Columns {
    party: usize,
    bar: usize,
    weight: usize,
}

fn read_rows(range: &Range<Data>) -> Result<Vec<AllotLine>, IngestErr> {
    let mut rows = range.rows().skip_while(|r| r.iter().all(is_blank));
    let cols = header(rows.next().ok_or(IngestErr::Layout)?)?;
    let mut lines = Vec::new();
    let mut bars = HashSet::new();
    let mut gap = false;
    for row in rows {
        if row.iter().all(is_blank) {
            gap = true;
            continue;
        }
        if gap {
            return Err(IngestErr::Layout);
        }
        let line = data_row(row, &cols)?;
        if !bars.insert(line.bar_no.clone()) {
            return Err(IngestErr::Layout);
        }
        lines.push(line);
    }
    if lines.is_empty() {
        return Err(IngestErr::Layout);
    }
    Ok(lines)
}

fn is_blank(cell: &Data) -> bool {
    match cell {
        Data::Empty => true,
        Data::String(s) => s.trim().is_empty(),
        _ => false,
    }
}

fn header(row: &[Data]) -> Result<Columns, IngestErr> {
    let (mut party, mut bar, mut weight) = (None, None, None);
    for (i, cell) in row.iter().enumerate() {
        let label = match cell {
            Data::Empty => continue,
            Data::String(s) => normalise(s),
            _ => return Err(IngestErr::Layout),
        };
        if label.is_empty() {
            continue;
        }
        let slot = if PARTY.contains(&label.as_str()) {
            &mut party
        } else if BAR.contains(&label.as_str()) {
            &mut bar
        } else if WEIGHT.contains(&label.as_str()) {
            &mut weight
        } else {
            return Err(IngestErr::Layout);
        };
        if slot.replace(i).is_some() {
            return Err(IngestErr::Layout);
        }
    }
    match (party, bar, weight) {
        (Some(party), Some(bar), Some(weight)) => Ok(Columns { party, bar, weight }),
        _ => Err(IngestErr::Layout),
    }
}

/// Trims, ASCII lower-cases and collapses inner whitespace runs to one space.
fn normalise(s: &str) -> String {
    s.split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

fn data_row(row: &[Data], cols: &Columns) -> Result<AllotLine, IngestErr> {
    for (i, cell) in row.iter().enumerate() {
        let wanted = i == cols.party || i == cols.bar || i == cols.weight;
        let typed_ok = matches!(
            cell,
            Data::Empty | Data::String(_) | Data::Int(_) | Data::Float(_)
        );
        if !typed_ok || wanted == is_blank(cell) {
            return Err(IngestErr::Layout);
        }
    }
    let party = match row.get(cols.party) {
        Some(Data::String(s)) => s.trim(),
        _ => return Err(IngestErr::Layout),
    };
    let bar_no = bar_text(row.get(cols.bar).ok_or(IngestErr::Layout)?)?;
    let weight = weight_qty(row.get(cols.weight).ok_or(IngestErr::Layout)?)?;
    Ok(AllotLine::new(party, bar_no, weight))
}

/// Bar number as text: strings kept as written, whole non-negative numbers as decimal text.
fn bar_text(cell: &Data) -> Result<String, IngestErr> {
    let text = match cell {
        Data::String(s) => s.trim().to_owned(),
        Data::Int(n) if *n >= 0 => n.to_string(),
        // 2^63 is the first f64 past i64::MAX; below it a whole f64 is an exact i64.
        Data::Float(f)
            if f.is_finite()
                && *f >= 0.0
                && *f < 9_223_372_036_854_775_808.0
                && f.fract() == 0.0 =>
        {
            format!("{f}")
        }
        _ => return Err(IngestErr::Layout),
    };
    let mut chars = text.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    if first_ok && chars.all(|c| c.is_ascii_alphanumeric() || c == '/' || c == '-') {
        Ok(text)
    } else {
        Err(IngestErr::Layout)
    }
}

/// Weight in kg as `Qty` at 1e-4, exact and greater than zero.
fn weight_qty(cell: &Data) -> Result<Qty, IngestErr> {
    let e4 = match cell {
        Data::String(s) => parse_e4(s.trim())?,
        Data::Int(n) => n.checked_mul(10_000).ok_or(IngestErr::Layout)?,
        Data::Float(f) if f.is_finite() => parse_e4(&format!("{f}"))?,
        _ => return Err(IngestErr::Layout),
    };
    if e4 <= 0 {
        return Err(IngestErr::Layout);
    }
    Ok(Qty::from_e4(e4))
}

/// Parses `digits[.d{1,4}]` to a count of 1e-4 units with checked integer maths.
fn parse_e4(text: &str) -> Result<i64, IngestErr> {
    let (whole, frac) = match text.split_once('.') {
        Some((w, f)) => (w, f),
        None => (text, ""),
    };
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(whole) || (text.contains('.') && !digits(frac)) || frac.len() > 4 {
        return Err(IngestErr::Layout);
    }
    let mut e4: i64 = 0;
    for b in whole
        .bytes()
        .chain(frac.bytes())
        .chain(std::iter::repeat_n(b'0', 4 - frac.len()))
    {
        e4 = e4
            .checked_mul(10)
            .and_then(|v| v.checked_add(i64::from(b - b'0')))
            .ok_or(IngestErr::Layout)?;
    }
    Ok(e4)
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    /// Endless zeros that count what was read.
    struct Zeros(usize);

    impl Read for Zeros {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            buf.fill(0);
            self.0 += buf.len();
            Ok(buf.len())
        }
    }

    #[test]
    fn xlsx_inflated_cap_boundary() {
        let cap = MAX_INFLATED_BYTES as u64;
        assert_eq!(drain(io::repeat(1).take(cap), 0), Ok(MAX_INFLATED_BYTES));
        assert_eq!(
            drain(io::repeat(1).take(cap + 1), 0),
            Err(IngestErr::Corrupt)
        );
        assert_eq!(
            drain(io::empty(), MAX_INFLATED_BYTES),
            Ok(MAX_INFLATED_BYTES)
        );
        assert_eq!(
            drain(io::repeat(1).take(5), MAX_INFLATED_BYTES - 5),
            Ok(MAX_INFLATED_BYTES)
        );
        assert_eq!(
            drain(io::repeat(1).take(6), MAX_INFLATED_BYTES - 5),
            Err(IngestErr::Corrupt)
        );
        // An endless entry is read only to cap + 1 bytes.
        let mut endless = Zeros(0);
        assert_eq!(drain(&mut endless, 0), Err(IngestErr::Corrupt));
        assert_eq!(endless.0, MAX_INFLATED_BYTES + 1);
    }

    #[test]
    fn xlsx_central_records_counted_in_bytes() {
        assert_eq!(central_records(b""), 0);
        assert_eq!(central_records(b"PK\x01"), 0);
        assert_eq!(
            central_records(b"PK\x01\x02PK\x03\x04xxPK\x01\x02PK\x05\x06"),
            2
        );
        let at_cap = b"PK\x01\x02".repeat(MAX_ZIP_ENTRIES);
        assert_eq!(central_records(&at_cap), MAX_ZIP_ENTRIES);
        assert_eq!(
            prescan(&b"PK\x01\x02".repeat(MAX_ZIP_ENTRIES + 1)),
            Err(IngestErr::Corrupt)
        );
    }

    #[test]
    fn xlsx_parse_e4_exact() {
        assert_eq!(parse_e4("120.321"), Ok(1_203_210));
        assert_eq!(parse_e4("1.0005"), Ok(10_005));
        assert_eq!(parse_e4("7"), Ok(70_000));
        assert_eq!(parse_e4("0.0001"), Ok(1));
        assert_eq!(parse_e4("922337203685477.5807"), Ok(i64::MAX));
    }

    #[test]
    fn xlsx_parse_e4_rejects() {
        for bad in [
            "",
            ".5",
            "5.",
            "1.00001",
            "1,000.5",
            "1e3",
            "-1",
            "+1",
            "1.2.3",
            " 1",
            "922337203685477.5808",
        ] {
            assert_eq!(parse_e4(bad), Err(IngestErr::Layout), "{bad:?}");
        }
    }

    #[test]
    fn xlsx_weight_cells() {
        assert_eq!(
            weight_qty(&Data::Float(120.321)),
            Ok(Qty::from_e4(1_203_210))
        );
        assert_eq!(weight_qty(&Data::Int(3)), Ok(Qty::from_e4(30_000)));
        assert_eq!(
            weight_qty(&Data::String(" 2.5 ".into())),
            Ok(Qty::from_e4(25_000))
        );
        for bad in [
            Data::Float(0.0),
            Data::Float(-1.5),
            Data::Float(f64::NAN),
            Data::Float(f64::INFINITY),
            Data::Float(1e300),
            Data::Int(0),
            Data::Int(i64::MAX),
            Data::Bool(true),
        ] {
            assert_eq!(weight_qty(&bad), Err(IngestErr::Layout), "{bad:?}");
        }
    }

    #[test]
    fn xlsx_bar_cells() {
        assert_eq!(bar_text(&Data::String(" 0012 ".into())), Ok("0012".into()));
        assert_eq!(bar_text(&Data::Int(101)), Ok("101".into()));
        assert_eq!(bar_text(&Data::Float(12.0)), Ok("12".into()));
        assert_eq!(
            bar_text(&Data::String("AB-12/3".into())),
            Ok("AB-12/3".into())
        );
        for bad in [
            Data::Float(12.5),
            Data::Float(-1.0),
            Data::Float(9_223_372_036_854_775_808.0),
            Data::Float(f64::NAN),
            Data::Int(-1),
            Data::String("-12".into()),
            Data::String("12 A".into()),
            Data::String(String::new()),
        ] {
            assert_eq!(bar_text(&bad), Err(IngestErr::Layout), "{bad:?}");
        }
    }
}

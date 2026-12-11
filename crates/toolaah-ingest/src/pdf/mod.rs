//! M28 PDF half: a pure `doc_extract` that reads one strict, generic bar table from a text PDF
//! (03-hld-modules §2 M28; FR-63; 04-lld/01-budgets-pure M28).
//!
//! The caller owns the rest: the killable child process, the 3 s deadline (`Timeout` is never
//! returned here) and the AI `doc_extract` fallback on `Layout` or `Timeout`. This code is pure:
//! no I/O, clock or global state, and the same bytes always give the same result.
//!
//! Accepted layout (anything else is `Layout`, so the file goes to the AI job):
//! - Input over 10 MiB is `TooLarge`, before any parsing. Text that `pdf-extract` cannot read,
//!   or a panic inside it, is `Corrupt`. Empty or whitespace-only text is `Layout`.
//! - Decompression bombs are `Corrupt` (CR-102 S-04). Before `pdf-extract` runs, a bounded
//!   pre-scan of the raw bytes (`scan.rs`) counts objects (`obj` headers plus every object
//!   stream's `/N`) and inflates every Flate stream into a fixed buffer. More than
//!   `MAX_PDF_OBJECTS` = 20 000 objects or any `/Size` above it, more than
//!   `MAX_INFLATED_BYTES` = 24 MiB inflated across all streams (inclusive; `/Length`, `/DL` and
//!   xref offsets are never the bound), a Flate chain longer than `MAX_FLATE_CHAIN` = 8, a filter
//!   it cannot measure (anything but Flate, or one image-only filter alone), a Flate stream whose
//!   PNG-predictor `/DecodeParms` ask lopdf for two rows over `MAX_PREDICTOR_BYTES` = 1 MiB
//!   together (lopdf zero-fills them before reading any data; real rows are a few KB) or
//!   `/Encrypt` is `Corrupt`. The LLD gives no value: 10 MiB of input plus 24 MiB inflated fits
//!   the 48 MB M28 working set with room left for lopdf's own structures.
//! - Exactly one header line with two labels: a bar-number label (`Bar No`, `Bar No.`,
//!   `Bar Number`, `Bar #`) then a weight label (`Weight`, `Wt`, `Net Wt`, optionally `(kg)`),
//!   case-insensitive. A weight label naming any unit other than kg is `Layout`.
//! - One or more rows of exactly two tokens, `bar_no weight`, follow the header; blank lines
//!   between rows are skipped. The table ends at the first other non-blank line or at a total
//!   line. A row-shaped line (bar number then a numeric token) after the table is `Layout`.
//! - `bar_no` is kept as written (leading zeros too): ASCII letters, digits, `/` and `-`,
//!   starting with a letter or digit. A repeated `bar_no` is `Layout`.
//! - A weight is digits with an optional `.` and 1 to 4 decimals, read exactly at 1e-4 with
//!   integer maths. More decimals, zero, a sign, a separator, any other character or i64
//!   overflow is `Layout` for the whole document.
//! - A line starting with `Total` may only end the table. It holds `[:] <n>` or `[:] <count> <n>`;
//!   a lone number must equal the checked weight sum or the row count, and with two numbers the
//!   first must equal the row count and the second the weight sum. Anything else is `Layout`.
//!   No total line is fine.
//! - `doc_type` comes from a title keyword: `packing list` -> `packing_list`, `delivery order` ->
//!   `delivery_order`, `invoice` -> `invoice` (words in the invoice-number label do not count).
//!   No keyword, or keywords for two types, is `None`.
//! - `invoice_no` follows `Invoice No`, `Invoice No.`, `Inv No`, `Inv. No.` or `Invoice #` and an
//!   optional `:`, as a token of letters, digits, `/` and `-` kept as written. No label, a label
//!   without a valid token, or labels with different values give `None`.
//! - `unsure_fields` lists `doc_type` then `invoice_no` for each that is `None`. Bars are never
//!   unsure.

mod scan;

use std::collections::HashSet;
use std::panic::catch_unwind;
use std::sync::LazyLock;

use regex::Regex;
use toolaah_ports::{DocExtract, ExtractBar, IngestErr};
use toolaah_types::Qty;

/// File cap: 10 MiB, inclusive (04-lld/01-budgets-pure M28).
const MAX_BYTES: usize = 10 * 1024 * 1024;
/// Inflated bytes across all streams, 24 MiB inclusive (CR-102 S-04; reasons in the module doc).
const MAX_INFLATED_BYTES: usize = 24 * 1024 * 1024;
/// Objects (headers plus object-stream `/N`) and any `/Size`, 20 000 inclusive (CR-102 S-04).
const MAX_PDF_OBJECTS: usize = 20_000;
/// Longest Flate chain measured; each stage holds its own decoder (CR-102 S-04).
const MAX_FLATE_CHAIN: usize = 8;
/// The two PNG-predictor rows lopdf allocates for one Flate stream, 1 MiB inclusive (CR-102 S-04).
const MAX_PREDICTOR_BYTES: usize = 1024 * 1024;

type Re = LazyLock<Result<Regex, regex::Error>>;

/// A bar-number label at the start of a line; group 1 is the rest of the line.
static HEADER: Re = LazyLock::new(|| Regex::new(r"(?i)^bar\s*(?:no\.?|number|#)(?:\s+(.*))?$"));
/// The weight label after the bar-number label; group 1 or 2 is a unit.
static WEIGHT_LABEL: Re = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:net\s*wt\.?|wt\.?|weight)(?:\s*\(\s*([a-z]+)\s*\)|\s+([a-z]+))?$")
});
/// A row: `bar_no` then one more token.
static ROW: Re = LazyLock::new(|| Regex::new(r"^([A-Za-z0-9][A-Za-z0-9/-]*)\s+(\S+)$"));
/// A numeric-looking token, used to spot row-shaped lines after the table.
static NUMERIC: Re = LazyLock::new(|| Regex::new(r"^[-+]?[0-9.,]*[0-9][0-9.,]*$"));
/// A total line; group 1 is the rest.
static TOTAL: Re = LazyLock::new(|| Regex::new(r"(?i)^total\b(.*)$"));
/// The numbers of a total line.
static TOTAL_BODY: Re = LazyLock::new(|| Regex::new(r"^\s*:?\s*(\S+)(?:\s+(\S+))?$"));
/// An invoice-number label.
static INVOICE_LABEL: Re = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:invoice\s*no\b\.?|inv\b\.?\s*no\b\.?|invoice\s*#)\s*:?")
});
/// The token after an invoice-number label.
static INVOICE_TOKEN: Re = LazyLock::new(|| Regex::new(r"^\s*([A-Za-z0-9][A-Za-z0-9/-]*)(?:\s|$)"));
/// `doc_type` keywords.
static PACKING_LIST: Re = LazyLock::new(|| Regex::new(r"(?i)\bpacking\s+list\b"));
static DELIVERY_ORDER: Re = LazyLock::new(|| Regex::new(r"(?i)\bdelivery\s+order\b"));
static INVOICE: Re = LazyLock::new(|| Regex::new(r"(?i)\binvoice\b"));

/// Reads a text PDF holding one generic bar table (FR-63). See the module doc for the rules.
pub fn doc_extract(file: &[u8]) -> Result<DocExtract, IngestErr> {
    if file.len() > MAX_BYTES {
        return Err(IngestErr::TooLarge);
    }
    catch_unwind(|| scan::prescan(file)).map_err(|_| IngestErr::Corrupt)??;
    let text = match catch_unwind(|| pdf_extract::extract_text_from_mem(file)) {
        Ok(Ok(text)) => text,
        Ok(Err(_)) | Err(_) => return Err(IngestErr::Corrupt),
    };
    if text.trim().is_empty() {
        return Err(IngestErr::Layout);
    }
    let bars = read_bars(&text)?;
    let doc_type = read_doc_type(&text)?;
    let invoice_no = read_invoice_no(&text)?;
    let mut unsure_fields = Vec::new();
    if doc_type.is_none() {
        unsure_fields.push("doc_type".to_owned());
    }
    if invoice_no.is_none() {
        unsure_fields.push("invoice_no".to_owned());
    }
    let mut doc = DocExtract::default();
    doc.doc_type = doc_type;
    doc.invoice_no = invoice_no;
    doc.bars = bars;
    doc.unsure_fields = unsure_fields;
    Ok(doc)
}

fn re(lazy: &'static Re) -> Result<&'static Regex, IngestErr> {
    lazy.as_ref().map_err(|_| IngestErr::Layout)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Before,
    Table,
    After,
}

/// Finds the single header, reads its rows and checks any total line.
fn read_bars(text: &str) -> Result<Vec<ExtractBar>, IngestErr> {
    let (header, row, numeric, total) = (re(&HEADER)?, re(&ROW)?, re(&NUMERIC)?, re(&TOTAL)?);
    let mut state = State::Before;
    let mut bars: Vec<ExtractBar> = Vec::new();
    let mut seen = HashSet::new();
    for line in text.lines().map(str::trim) {
        if let Some(caps) = header.captures(line) {
            if state != State::Before {
                return Err(IngestErr::Layout);
            }
            check_weight_label(caps.get(1).map_or("", |m| m.as_str()))?;
            state = State::Table;
            continue;
        }
        if line.is_empty() {
            continue;
        }
        if let Some(caps) = total.captures(line) {
            if state != State::Table {
                return Err(IngestErr::Layout);
            }
            check_total(caps.get(1).map_or("", |m| m.as_str()), &bars)?;
            state = State::After;
            continue;
        }
        let caps = row.captures(line);
        let fields = caps
            .as_ref()
            .and_then(|c| Some((c.get(1)?.as_str(), c.get(2)?.as_str())));
        match (state, fields) {
            (State::Table, Some((bar_no, weight))) => {
                let weight = parse_weight(weight).ok_or(IngestErr::Layout)?;
                if !seen.insert(bar_no) {
                    return Err(IngestErr::Layout);
                }
                bars.push(ExtractBar::new(bar_no, weight));
            }
            (State::Table, None) => state = State::After,
            (State::After, Some((_, weight))) if numeric.is_match(weight) => {
                return Err(IngestErr::Layout);
            }
            _ => {}
        }
    }
    if bars.is_empty() {
        return Err(IngestErr::Layout);
    }
    Ok(bars)
}

/// The header must name exactly a weight column, in kg or with no unit.
fn check_weight_label(label: &str) -> Result<(), IngestErr> {
    let caps = re(&WEIGHT_LABEL)?
        .captures(label.trim())
        .ok_or(IngestErr::Layout)?;
    match caps.get(1).or_else(|| caps.get(2)) {
        Some(unit) if !unit.as_str().eq_ignore_ascii_case("kg") => Err(IngestErr::Layout),
        _ => Ok(()),
    }
}

/// A stated total must equal the checked weight sum or the row count.
fn check_total(body: &str, bars: &[ExtractBar]) -> Result<(), IngestErr> {
    let caps = re(&TOTAL_BODY)?.captures(body).ok_or(IngestErr::Layout)?;
    let mut sum: i64 = 0;
    for bar in bars {
        sum = sum.checked_add(bar.weight.e4()).ok_or(IngestErr::Layout)?;
    }
    let count = u64::try_from(bars.len()).map_err(|_| IngestErr::Layout)?;
    let is_sum = |tok: &str| parse_weight(tok).is_some_and(|w| w.e4() == sum);
    let is_count = |tok: &str| parse_count(tok) == Some(count);
    let ok = match (caps.get(1), caps.get(2)) {
        (Some(one), None) => is_sum(one.as_str()) || is_count(one.as_str()),
        (Some(first), Some(second)) => is_count(first.as_str()) && is_sum(second.as_str()),
        _ => false,
    };
    if ok { Ok(()) } else { Err(IngestErr::Layout) }
}

/// Exact weight at 1e-4: digits, optionally `.` and 1 to 4 digits, greater than zero.
fn parse_weight(tok: &str) -> Option<Qty> {
    let (int, frac) = match tok.split_once('.') {
        Some((int, frac)) if !frac.is_empty() && frac.len() <= 4 => (int, frac),
        Some(_) => return None,
        None => (tok, ""),
    };
    let mut e4 = digits(int)?.checked_mul(10_000)?;
    let mut scale = 1_000;
    for b in frac.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        e4 = e4.checked_add(i64::from(b - b'0').checked_mul(scale)?)?;
        scale /= 10;
    }
    (e4 > 0).then_some(Qty::from_e4(e4))
}

/// A bar count: plain digits.
fn parse_count(tok: &str) -> Option<u64> {
    u64::try_from(digits(tok)?).ok()
}

/// A non-empty run of ASCII digits as i64.
fn digits(tok: &str) -> Option<i64> {
    if tok.is_empty() {
        return None;
    }
    let mut n: i64 = 0;
    for b in tok.bytes() {
        if !b.is_ascii_digit() {
            return None;
        }
        n = n.checked_mul(10)?.checked_add(i64::from(b - b'0'))?;
    }
    Some(n)
}

/// One `doc_type` keyword across the text, ignoring the invoice-number label.
fn read_doc_type(text: &str) -> Result<Option<String>, IngestErr> {
    let label = re(&INVOICE_LABEL)?;
    let kinds = [
        (re(&PACKING_LIST)?, "packing_list"),
        (re(&DELIVERY_ORDER)?, "delivery_order"),
        (re(&INVOICE)?, "invoice"),
    ];
    let mut found: Option<&str> = None;
    for line in text.lines() {
        let line = label.replace_all(line, " ");
        for &(kw, kind) in &kinds {
            if kw.is_match(&line) {
                match found {
                    Some(prev) if prev != kind => return Ok(None),
                    _ => found = Some(kind),
                }
            }
        }
    }
    Ok(found.map(str::to_owned))
}

/// The token after every invoice-number label; all must be valid and equal.
fn read_invoice_no(text: &str) -> Result<Option<String>, IngestErr> {
    let (label, token) = (re(&INVOICE_LABEL)?, re(&INVOICE_TOKEN)?);
    let mut found: Option<&str> = None;
    for line in text.lines() {
        for m in label.find_iter(line) {
            let rest = line.get(m.end()..).unwrap_or_default();
            let Some(value) = token.captures(rest).and_then(|c| c.get(1)) else {
                return Ok(None);
            };
            match found {
                Some(prev) if prev != value.as_str() => return Ok(None),
                _ => found = Some(value.as_str()),
            }
        }
    }
    Ok(found.map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdf_every_regex_compiles() {
        for lazy in [
            &HEADER,
            &WEIGHT_LABEL,
            &ROW,
            &NUMERIC,
            &TOTAL,
            &TOTAL_BODY,
            &INVOICE_LABEL,
            &INVOICE_TOKEN,
            &PACKING_LIST,
            &DELIVERY_ORDER,
            &INVOICE,
        ] {
            assert!(lazy.is_ok());
        }
    }

    #[test]
    fn pdf_weight_parser_is_exact() {
        assert_eq!(parse_weight("120.321"), Some(Qty::from_e4(1_203_210)));
        assert_eq!(parse_weight("1.0005"), Some(Qty::from_e4(10_005)));
        assert_eq!(parse_weight("7"), Some(Qty::from_e4(70_000)));
        for bad in [
            "1.00051",
            "0",
            "0.0000",
            "-2.5",
            "+2.5",
            "1,000.5",
            "1.",
            ".5",
            "1.2.3",
            "1e3",
            "",
            "922337203685478",
        ] {
            assert_eq!(parse_weight(bad), None, "{bad}");
        }
    }

    #[test]
    fn pdf_layout_rules() {
        let doc = |lines: &str| {
            let mut text = String::from("PACKING LIST\nInvoice No: A-1\n");
            text.push_str(lines);
            read_bars(&text).map(|bars| bars.len())
        };
        assert_eq!(doc("Bar #  Wt\n1 1\n\n2 2\nTotal 2 3"), Ok(2));
        assert_eq!(doc("Bar Number Net Wt (KG)\nA/1 1.5\nTotal 1.5"), Ok(1));
        assert_eq!(
            doc("Bar No. Weight\n1 1\nThanks\n2 2"),
            Err(IngestErr::Layout)
        );
        assert_eq!(doc("Bar No Weight (tola)\n1 1"), Err(IngestErr::Layout));
        assert_eq!(doc("Bar No Weight Purity\n1 1"), Err(IngestErr::Layout));
        assert_eq!(
            doc("Bar No Weight\n1 1\nBar No Weight\n2 2"),
            Err(IngestErr::Layout)
        );
        assert_eq!(doc("Bar No Weight\n1 1\nTotal"), Err(IngestErr::Layout));
        assert_eq!(doc("Bar No Weight\n1 1 2"), Err(IngestErr::Layout));
    }

    #[test]
    fn pdf_doc_type_and_invoice_no() {
        let pair = |text: &str| (read_doc_type(text), read_invoice_no(text));
        assert_eq!(
            pair("Invoice\nInv. No.: X/1"),
            (Ok(Some("invoice".to_owned())), Ok(Some("X/1".to_owned())))
        );
        assert_eq!(
            pair("Delivery Order\nInvoice # 9"),
            (
                Ok(Some("delivery_order".to_owned())),
                Ok(Some("9".to_owned()))
            )
        );
        assert_eq!(
            pair("Packing List\nInvoice\nInv No 1\nInv No 2"),
            (Ok(None), Ok(None))
        );
        assert_eq!(pair("Hello"), (Ok(None), Ok(None)));
    }
}

//! Strict parse of the provisional `sheet_mirror` payload (see the module doc in `mod.rs`).
//!
//! The crate takes no JSON dependency (02-shared-files §1), so this reads exactly the payload
//! shape: RFC 8259 syntax, no unknown, duplicate or missing fields, string cells only.

use std::collections::HashSet;

use toolaah_ports::{Error, ErrorCode, FieldErr};

use super::seam::Row;

/// The parsed payload: one tab and its rows in order.
#[derive(Debug)]
pub(super) struct Payload {
    pub(super) tab: String,
    pub(super) rows: Vec<Row>,
}

/// Parses and validates the whole payload. Details and rules never echo cell contents.
pub(super) fn parse(payload: &str) -> Result<Payload, Error> {
    let parsed = Parser {
        rest: payload.as_bytes(),
    }
    .payload()
    .map_err(|e| invalid(vec![FieldErr::new(e.path, e.rule)]))?;

    let mut fields = Vec::new();
    if parsed.tab.trim().is_empty() {
        fields.push(FieldErr::new("tab", "required"));
    }
    let mut seen = HashSet::with_capacity(parsed.rows.len());
    for (i, row) in parsed.rows.iter().enumerate() {
        if row.id.is_empty() {
            fields.push(FieldErr::new(format!("rows[{i}].id"), "required"));
        } else if !seen.insert(row.id.as_str()) {
            fields.push(FieldErr::new(format!("rows[{i}].id"), "unique"));
        }
    }
    if fields.is_empty() {
        Ok(parsed)
    } else {
        Err(invalid(fields))
    }
}

fn invalid(fields: Vec<FieldErr>) -> Error {
    let mut err = Error::new(ErrorCode::Validation, "invalid sheet_mirror payload");
    err.fields.extend(fields);
    err
}

/// Where and why the parse stopped. `rule` is `json` for bad syntax and `shape` for valid JSON
/// outside the payload shape.
struct ParseErr {
    path: String,
    rule: &'static str,
}

fn err(path: &str, rule: &'static str) -> ParseErr {
    ParseErr {
        path: path.to_owned(),
        rule,
    }
}

struct Parser<'a> {
    rest: &'a [u8],
}

impl Parser<'_> {
    fn payload(&mut self) -> Result<Payload, ParseErr> {
        let (mut tab, mut rows) = (None, None);
        self.object("payload", |p, key| match key {
            "tab" if tab.is_none() => {
                tab = Some(p.string_value("tab")?);
                Ok(())
            }
            "rows" if rows.is_none() => {
                rows = Some(p.rows()?);
                Ok(())
            }
            "tab" | "rows" => Err(err(key, "duplicate_field")),
            _ => Err(err("payload", "unknown_field")),
        })?;
        self.skip_ws();
        if !self.rest.is_empty() {
            return Err(err("payload", "json"));
        }
        Ok(Payload {
            tab: tab.ok_or_else(|| err("tab", "required"))?,
            rows: rows.ok_or_else(|| err("rows", "required"))?,
        })
    }

    fn rows(&mut self) -> Result<Vec<Row>, ParseErr> {
        let mut rows = Vec::new();
        self.array("rows", |p| {
            let path = format!("rows[{}]", rows.len());
            rows.push(p.row(&path)?);
            Ok(())
        })?;
        Ok(rows)
    }

    fn row(&mut self, path: &str) -> Result<Row, ParseErr> {
        let (mut id, mut cells) = (None, None);
        self.object(path, |p, key| match key {
            "id" if id.is_none() => {
                id = Some(p.string_value(&format!("{path}.id"))?);
                Ok(())
            }
            "cells" if cells.is_none() => {
                cells = Some(p.cells(&format!("{path}.cells"))?);
                Ok(())
            }
            "id" | "cells" => Err(err(&format!("{path}.{key}"), "duplicate_field")),
            _ => Err(err(path, "unknown_field")),
        })?;
        Ok(Row {
            id: id.ok_or_else(|| err(&format!("{path}.id"), "required"))?,
            cells: cells.ok_or_else(|| err(&format!("{path}.cells"), "required"))?,
        })
    }

    fn cells(&mut self, path: &str) -> Result<Vec<String>, ParseErr> {
        let mut cells = Vec::new();
        self.array(path, |p| {
            let cell = p.string_value(&format!("{path}[{}]", cells.len()))?;
            cells.push(cell);
            Ok(())
        })?;
        Ok(cells)
    }

    /// `{ "key": <value>, ... }`; `field` reads each value after its key.
    fn object(
        &mut self,
        path: &str,
        mut field: impl FnMut(&mut Self, &str) -> Result<(), ParseErr>,
    ) -> Result<(), ParseErr> {
        self.open(b'{', path)?;
        if self.eat(b'}') {
            return Ok(());
        }
        loop {
            self.skip_ws();
            if self.rest.first() != Some(&b'"') {
                return Err(err(path, "json"));
            }
            let key = self.string(path)?;
            if !self.eat(b':') {
                return Err(err(path, "json"));
            }
            field(self, &key)?;
            if self.eat(b'}') {
                return Ok(());
            }
            if !self.eat(b',') {
                return Err(err(path, "json"));
            }
        }
    }

    /// `[ <value>, ... ]`; `item` reads each value.
    fn array(
        &mut self,
        path: &str,
        mut item: impl FnMut(&mut Self) -> Result<(), ParseErr>,
    ) -> Result<(), ParseErr> {
        self.open(b'[', path)?;
        if self.eat(b']') {
            return Ok(());
        }
        loop {
            item(self)?;
            if self.eat(b']') {
                return Ok(());
            }
            if !self.eat(b',') {
                return Err(err(path, "json"));
            }
        }
    }

    fn string_value(&mut self, path: &str) -> Result<String, ParseErr> {
        self.skip_ws();
        if self.rest.first() == Some(&b'"') {
            self.string(path)
        } else {
            Err(self.not_value(path))
        }
    }

    /// Opens an object or array value at `path`.
    fn open(&mut self, open: u8, path: &str) -> Result<(), ParseErr> {
        self.skip_ws();
        if self.eat(open) {
            Ok(())
        } else {
            Err(self.not_value(path))
        }
    }

    /// The error for a wrong value: `shape` if another JSON value starts here, else `json`.
    fn not_value(&self, path: &str) -> ParseErr {
        match self.rest.first() {
            Some(b'{' | b'[' | b'"' | b'-' | b'0'..=b'9' | b't' | b'f' | b'n') => {
                err(path, "shape")
            }
            _ => err(path, "json"),
        }
    }

    /// A string token starting at its opening quote, with escapes decoded.
    fn string(&mut self, path: &str) -> Result<String, ParseErr> {
        let bad = || err(path, "json");
        self.bump();
        let mut out = Vec::new();
        loop {
            match self.bump().ok_or_else(bad)? {
                b'"' => break,
                b'\\' => {
                    let c = match self.bump().ok_or_else(bad)? {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => self.unicode_escape().ok_or_else(bad)?,
                        _ => return Err(bad()),
                    };
                    out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                }
                b if b < 0x20 => return Err(bad()),
                b => out.push(b),
            }
        }
        // The input is a `str` split only at ASCII bytes, so this holds.
        String::from_utf8(out).map_err(|_| bad())
    }

    /// The char after `\u`: one BMP escape or a surrogate pair of two escapes.
    fn unicode_escape(&mut self) -> Option<char> {
        let hi = self.hex4()?;
        if (0xD800..=0xDBFF).contains(&hi) {
            if self.bump()? != b'\\' || self.bump()? != b'u' {
                return None;
            }
            let lo = self.hex4()?;
            char::decode_utf16([hi, lo]).next()?.ok()
        } else {
            char::from_u32(u32::from(hi))
        }
    }

    fn hex4(&mut self) -> Option<u16> {
        let (digits, rest) = self.rest.split_first_chunk::<4>()?;
        if !digits.iter().all(u8::is_ascii_hexdigit) {
            return None;
        }
        self.rest = rest;
        u16::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
    }

    /// Skips whitespace, then consumes `b` if it is next.
    fn eat(&mut self, b: u8) -> bool {
        self.skip_ws();
        if self.rest.first() == Some(&b) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn bump(&mut self) -> Option<u8> {
        let (&b, rest) = self.rest.split_first()?;
        self.rest = rest;
        Some(b)
    }

    fn skip_ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.rest.first() {
            self.bump();
        }
    }
}

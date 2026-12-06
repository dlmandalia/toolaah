//! Minimal JSON writer for the report body: qty as JSON strings of the i64, ids as integers, flags as
//! booleans, nested arrays of objects. Strings are escaped per RFC 8259 §7.

use std::fmt::Write;

/// Builds one JSON object text, fields in call order.
pub(crate) struct Obj {
    out: String,
}

impl Obj {
    pub(crate) fn new() -> Obj {
        Obj {
            out: String::from("{"),
        }
    }

    pub(crate) fn int(mut self, key: &str, value: i64) -> Obj {
        self.key(key);
        // Writing to a String never fails.
        let _ = write!(self.out, "{value}");
        self
    }

    /// A qty: the i64 as a JSON string.
    pub(crate) fn qty(mut self, key: &str, value: i64) -> Obj {
        self.key(key);
        let _ = write!(self.out, "\"{value}\"");
        self
    }

    /// A qty that is written only when it is not 0 (CR-062 `netted`).
    pub(crate) fn qty_nonzero(self, key: &str, value: i64) -> Obj {
        if value == 0 { self } else { self.qty(key, value) }
    }

    pub(crate) fn str(mut self, key: &str, value: &str) -> Obj {
        self.key(key);
        push_string(&mut self.out, value);
        self
    }

    pub(crate) fn opt_str(mut self, key: &str, value: Option<&str>) -> Obj {
        match value {
            Some(v) => self.str(key, v),
            None => {
                self.key(key);
                self.out.push_str("null");
                self
            }
        }
    }

    pub(crate) fn bool(mut self, key: &str, value: bool) -> Obj {
        self.key(key);
        self.out.push_str(if value { "true" } else { "false" });
        self
    }

    /// An array of already-written JSON objects.
    pub(crate) fn array(mut self, key: &str, items: Vec<String>) -> Obj {
        self.key(key);
        self.out.push('[');
        self.out.push_str(&items.join(","));
        self.out.push(']');
        self
    }

    pub(crate) fn finish(mut self) -> String {
        self.out.push('}');
        self.out
    }

    fn key(&mut self, key: &str) {
        if self.out.len() > 1 {
            self.out.push(',');
        }
        push_string(&mut self.out, key);
        self.out.push(':');
    }
}

/// Appends `s` as a JSON string: `"` and `\` escaped, control characters as `\u00XX`.
fn push_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

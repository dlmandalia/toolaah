//! Minimal JSON object writer for page items: integer, string and null values, strings escaped
//! per RFC 8259 §7.

use std::fmt::Write;

/// Builds one JSON object text, fields in call order.
pub(crate) struct JsonObject {
    out: String,
}

impl JsonObject {
    pub(crate) fn new() -> JsonObject {
        JsonObject {
            out: String::from("{"),
        }
    }

    pub(crate) fn int(mut self, key: &str, value: i64) -> JsonObject {
        self.key(key);
        // Writing to a String never fails.
        let _ = write!(self.out, "{value}");
        self
    }

    pub(crate) fn str(mut self, key: &str, value: &str) -> JsonObject {
        self.key(key);
        push_string(&mut self.out, value);
        self
    }

    pub(crate) fn opt_str(self, key: &str, value: Option<&str>) -> JsonObject {
        match value {
            Some(v) => self.str(key, v),
            None => {
                let mut this = self;
                this.key(key);
                this.out.push_str("null");
                this
            }
        }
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

/// Appends `s` as a JSON string: `"` and `\` escaped, control characters as short or `\u00XX` escapes.
fn push_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c < '\u{20}' => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::JsonObject;

    #[test]
    fn views_json_object_escapes_rfc_8259() {
        let text = JsonObject::new()
            .int("n", -5)
            .str("s", "q\"b\\s/\u{8}\u{c}\n\r\t\u{0}\u{1f} é")
            .opt_str("none", None)
            .opt_str("some", Some("x"))
            .finish();
        assert_eq!(
            text,
            r#"{"n":-5,"s":"q\"b\\s/\b\f\n\r\t\u0000\u001f é","none":null,"some":"x"}"#
        );
        assert_eq!(JsonObject::new().finish(), "{}");
    }
}

//! Strict parse of the provisional `sheet_mirror` payload (see the module doc in `mod.rs`).

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::error::Category;
use toolaah_ports::{Error, ErrorCode, FieldErr};

use super::seam::Row;

/// The parsed payload: one tab and its rows in order.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Payload {
    pub(super) tab: String,
    pub(super) rows: Vec<Row>,
}

/// Parses and validates the whole payload. Details and rules never echo cell contents.
pub(super) fn parse(payload: &str) -> Result<Payload, Error> {
    let parsed: Payload = serde_json::from_str(payload).map_err(|e| {
        // serde_json messages can quote values, so only the category is reported.
        let rule = match e.classify() {
            Category::Syntax | Category::Eof | Category::Io => "json",
            Category::Data => "shape",
        };
        invalid(vec![FieldErr::new("payload", rule)])
    })?;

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

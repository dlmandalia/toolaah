//! Digest payload JSON for `outbox.payload` (contracts/sql/0012_outbox.sql; 02-prd-channels FR-65).

use serde_json::{Map, Value};
use toolaah_clock::IstDate;
use toolaah_ports::{Error, ErrorCode};

use super::source::{DayFigures, Section};

/// Section keys and titles in FR-65 order (02-prd-channels FR-65).
pub const SECTIONS: [(&str, &str); 8] = [
    ("bookings", "Bookings"),
    ("fixes", "Fixes"),
    ("allocations", "Allocations"),
    ("dos", "DOs"),
    ("holds", "Holds"),
    ("awaiting_premium", "Awaiting premium"),
    ("open_questions", "Open questions"),
    ("ui_edits", "UI edits"),
];

/// `YYYY-MM-DD`, zero padded.
pub(super) fn iso_date(date: IstDate) -> String {
    format!("{:04}-{:02}-{:02}", date.year, date.month, date.day)
}

/// Builds the digest JSON: `date`, `group_id`, eight `sections` and the plain-text `text`.
pub fn digest_payload(
    date: IstDate,
    group_id: &str,
    figures: &DayFigures,
) -> Result<String, Error> {
    let by_key: [&Section; 8] = [
        &figures.bookings,
        &figures.fixes,
        &figures.allocations,
        &figures.dos,
        &figures.holds,
        &figures.awaiting_premium,
        &figures.open_questions,
        &figures.ui_edits,
    ];
    let day = iso_date(date);
    let mut text = vec![format!("Daily digest {day}")];
    let mut sections = Vec::with_capacity(SECTIONS.len());
    for ((key, title), section) in SECTIONS.iter().zip(by_key) {
        text.push(format!("{title}: {}", section.count));
        if section.refs.is_empty() {
            text.push("- none".to_owned());
        }
        text.extend(section.refs.iter().map(|r| format!("- {r}")));

        let mut obj = Map::new();
        obj.insert("key".to_owned(), Value::from(*key));
        obj.insert("title".to_owned(), Value::from(*title));
        obj.insert("count".to_owned(), Value::from(section.count));
        obj.insert("refs".to_owned(), Value::from(section.refs.clone()));
        sections.push(Value::Object(obj));
    }

    let mut root = Map::new();
    root.insert("date".to_owned(), Value::from(day));
    root.insert("group_id".to_owned(), Value::from(group_id));
    root.insert("sections".to_owned(), Value::Array(sections));
    root.insert("text".to_owned(), Value::from(text.join("\n")));
    serde_json::to_string(&Value::Object(root))
        .map_err(|e| Error::new(ErrorCode::Internal, format!("digest payload: {e}")))
}

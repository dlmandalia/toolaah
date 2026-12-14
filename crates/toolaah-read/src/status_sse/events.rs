//! `events` reader over the `event` ledger (contracts/sql/0010; paths/read.yaml `listEvents`;
//! CR-153).

use std::fmt::Write as _;

use toolaah_ports::{Error, ErrorCode, FieldErr, Page, PageReq};

use super::reader::{MAX_LIMIT, StoreFuture, push_json_str};

/// Tag of the opaque keyset cursor; the rest is the last returned `seq`.
const CURSOR_TAG: &str = "e:";

/// One `event` row, the columns `listEvents` exposes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventRow {
    /// `seq`.
    pub seq: i64,
    /// `at` as RFC 3339 UTC text.
    pub at: String,
    /// `actor`.
    pub actor: String,
    /// `source`: `wa`, `ui` or `system`.
    pub source: String,
    /// `action`.
    pub action: String,
    /// `object_type`.
    pub object_type: String,
    /// `object_id` (column text).
    pub object_id: String,
    /// `before` as JSON text; `None` for SQL NULL.
    pub before: Option<String>,
    /// `after` as JSON text; `None` for SQL NULL.
    pub after: Option<String>,
    /// `version`.
    pub version: i32,
}

/// Read-only storage the events reader goes through; it has no write method.
///
/// Written in the form `#[async_trait]` expands to, as [`super::StatusStore`].
pub trait EventStore: Send + Sync {
    /// Up to `limit` rows with `seq > after_seq` (all rows when `None`) matching each filter that
    /// is `Some`, ascending by `seq`.
    fn events<'life0, 'async_trait>(
        &'life0 self,
        object_type: Option<String>,
        object_id: Option<String>,
        after_seq: Option<i64>,
        limit: u16,
    ) -> StoreFuture<'async_trait, Vec<EventRow>>
    where
        'life0: 'async_trait,
        Self: 'async_trait;
}

/// Serves `GET /events` pages from an `EventStore`.
#[derive(Debug)]
pub struct EventsReader<E> {
    store: E,
}

impl<E: EventStore> EventsReader<E> {
    /// Builds a reader over `store`.
    pub fn new(store: E) -> EventsReader<E> {
        EventsReader { store }
    }

    /// One page of events ascending by `seq`; each item is a JSON object text. `VALIDATION` for
    /// a limit outside 1 to 200 or a cursor this reader did not issue, before any read.
    pub async fn events(
        &self,
        object_type: Option<String>,
        object_id: Option<i64>,
        page: PageReq,
    ) -> Result<Page, Error> {
        if page.limit == 0 || page.limit > MAX_LIMIT {
            let mut err = Error::new(ErrorCode::Validation, "limit must be 1 to 200");
            err.fields.push(FieldErr::new("limit", "1 to 200"));
            return Err(err);
        }
        let after = page.cursor.as_deref().map(parse_cursor).transpose()?;
        let object_id = object_id.map(|id| id.to_string());
        // One extra row tells whether another page follows.
        let mut rows = self
            .store
            .events(object_type, object_id, after, page.limit + 1)
            .await?;
        let more = rows.len() > usize::from(page.limit);
        rows.truncate(usize::from(page.limit));
        let mut out = Page::default();
        out.next_cursor = match rows.last() {
            Some(last) if more => Some(format!("{CURSOR_TAG}{}", last.seq)),
            _ => None,
        };
        out.items = rows.iter().map(item_json).collect();
        Ok(out)
    }
}

/// The `seq` in a cursor this reader issued; `VALIDATION` on `cursor` for anything else.
fn parse_cursor(cursor: &str) -> Result<i64, Error> {
    let invalid = || {
        let mut err = Error::new(ErrorCode::Validation, "cursor is not a cursor of this view");
        err.fields
            .push(FieldErr::new("cursor", "opaque cursor from this view"));
        err
    };
    let digits = cursor.strip_prefix(CURSOR_TAG).ok_or_else(invalid)?;
    match digits.parse::<i64>() {
        Ok(seq) if seq >= 0 && seq.to_string() == digits => Ok(seq),
        _ => Err(invalid()),
    }
}

/// The row as JSON object text; `before` / `after` are embedded as the JSON text they hold.
fn item_json(row: &EventRow) -> String {
    let mut s = String::with_capacity(
        160 + row.actor.len()
            + row.action.len()
            + row.before.as_ref().map_or(0, String::len)
            + row.after.as_ref().map_or(0, String::len),
    );
    // Writing to a String cannot fail.
    let _ = write!(s, "{{\"seq\":{},\"at\":", row.seq);
    push_json_str(&mut s, &row.at);
    for (key, v) in [
        ("actor", &row.actor),
        ("source", &row.source),
        ("action", &row.action),
        ("object_type", &row.object_type),
        ("object_id", &row.object_id),
    ] {
        let _ = write!(s, ",\"{key}\":");
        push_json_str(&mut s, v);
    }
    for (key, v) in [("before", &row.before), ("after", &row.after)] {
        let _ = write!(s, ",\"{key}\":{}", v.as_deref().unwrap_or("null"));
    }
    let _ = write!(s, ",\"version\":{}}}", row.version);
    s
}

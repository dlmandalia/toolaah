//! `status` reader over `v_trade_position` (contracts/sql/0105; FR-62 "Is it posted?").

use std::fmt::Write as _;
use std::future::Future;
use std::pin::Pin;

use toolaah_ports::{Error, ErrorCode, Page, PageReq};
use toolaah_types::{TradeId, Version};

/// Largest page `limit` (paths/read.yaml: page <= 200).
pub const MAX_LIMIT: u16 = 200;

/// Prefix of the opaque keyset cursor; the rest is the last returned `trade_id`.
const CURSOR_PREFIX: &str = "p";

/// Boxed `Send` future, the shape `async_trait` gives each method.
pub type StoreFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, Error>> + Send + 'a>>;

/// One `v_trade_position` row: a non-void trade and its delivery position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PositionRow {
    /// `trade_id` (`trade.id`).
    pub trade_id: TradeId,
    /// `ref` (`trade.ref`).
    pub trade_ref: String,
    /// `version` (`trade.version`).
    pub version: Version,
    /// `qty` (`trade.qty`, 1e-4 base unit).
    pub qty: i64,
    /// `delivered_qty` (`trade_delivery_v`).
    pub delivered_qty: i64,
    /// `pending` (`trade_delivery_v`).
    pub pending: i64,
    /// `status`: `OPEN`, `PART_DELIVERED` or `DELIVERED` (`trade_delivery_v`).
    pub status: String,
}

/// Read-only storage the status reader goes through; it has no write method.
///
/// The method is written out in the form `#[async_trait]` expands to (`async-trait` is a
/// dev-dependency of this crate only), so an implementor writes `#[async_trait] impl StatusStore`
/// with a plain `async fn`.
pub trait StatusStore: Send + Sync {
    /// Up to `limit` rows of `v_trade_position` with `trade_id > after` (all rows when `None`),
    /// ascending by `trade_id`.
    fn positions<'life0, 'async_trait>(
        &'life0 self,
        after: Option<TradeId>,
        limit: u16,
    ) -> StoreFuture<'async_trait, Vec<PositionRow>>
    where
        'life0: 'async_trait,
        Self: 'async_trait;
}

/// Serves `GET /status` pages from a `StatusStore` (03-hld-modules §2 M26).
#[derive(Debug)]
pub struct StatusReader<S> {
    store: S,
}

impl<S: StatusStore> StatusReader<S> {
    /// Builds a reader over `store`.
    pub fn new(store: S) -> StatusReader<S> {
        StatusReader { store }
    }

    /// One page of positions ascending by `trade_id`; each item is a JSON object text.
    /// `VALIDATION` for a limit outside 1 to 200 or a malformed cursor, before any read.
    pub async fn status(&self, page: PageReq) -> Result<Page, Error> {
        if page.limit == 0 || page.limit > MAX_LIMIT {
            return Err(Error::new(ErrorCode::Validation, "limit must be 1 to 200"));
        }
        let after = page.cursor.as_deref().map(parse_cursor).transpose()?;
        // One extra row tells whether another page follows.
        let mut rows = self.store.positions(after, page.limit + 1).await?;
        let more = rows.len() > usize::from(page.limit);
        rows.truncate(usize::from(page.limit));
        let mut out = Page::default();
        out.next_cursor = match rows.last() {
            Some(last) if more => Some(format!("{CURSOR_PREFIX}{}", last.trade_id.get())),
            _ => None,
        };
        out.items = rows.iter().map(item_json).collect();
        Ok(out)
    }
}

/// The `trade_id` in a cursor this reader issued; `VALIDATION` for anything else.
fn parse_cursor(cursor: &str) -> Result<TradeId, Error> {
    let invalid = || Error::new(ErrorCode::Validation, "malformed cursor");
    let digits = cursor.strip_prefix(CURSOR_PREFIX).ok_or_else(invalid)?;
    let id: i64 = digits.parse().map_err(|_| invalid())?;
    if id < 0 || id.to_string() != digits {
        return Err(invalid());
    }
    Ok(TradeId::new(id))
}

/// The row as JSON object text, integers as numbers (no JSON crate in this crate).
fn item_json(row: &PositionRow) -> String {
    let mut s = String::with_capacity(128 + row.trade_ref.len() + row.status.len());
    // Writing to a String cannot fail.
    let _ = write!(s, "{{\"trade_id\":{},\"ref\":", row.trade_id.get());
    push_json_str(&mut s, &row.trade_ref);
    let _ = write!(
        s,
        ",\"version\":{},\"qty\":{},\"delivered_qty\":{},\"pending\":{},\"status\":",
        row.version.get(),
        row.qty,
        row.delivered_qty,
        row.pending
    );
    push_json_str(&mut s, &row.status);
    s.push('}');
    s
}

/// Appends `v` as a quoted JSON string (RFC 8259 §7).
pub(super) fn push_json_str(s: &mut String, v: &str) {
    s.push('"');
    for c in v.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '\t' => s.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(s, "\\u{:04x}", u32::from(c));
            }
            c => s.push(c),
        }
    }
    s.push('"');
}

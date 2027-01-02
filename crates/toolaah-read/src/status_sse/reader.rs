//! `status` reader over `v_trade_position` (contracts/sql/0105; FR-62 "Is it posted?").
//!
//! CR-224: a walk starts with the Overview summary from `StatusStore::summary` (the gold
//! `position`, the silver `position`, the `desk`), then the `v_trade_position` rows. Cursors:
//! `o:1`, `o:2`, `o:3` resume after the n-th summary item; `p<trade_id>` after that trade row,
//! summary done. The summary is read only when a page starts in it.

use std::fmt::Write as _;
use std::future::Future;
use std::pin::Pin;

use toolaah_ports::{Error, ErrorCode, Page, PageReq};
use toolaah_types::{TradeId, Version};

use crate::views::e4_decimal;

/// Largest page `limit` (paths/read.yaml: page <= 200).
pub const MAX_LIMIT: u16 = 200;

/// Prefix of the opaque keyset cursor; the rest is the last returned `trade_id`.
const CURSOR_PREFIX: &str = "p";

/// Prefix of a summary cursor; the rest is how many summary items were returned (1 to 3).
const SUMMARY_PREFIX: &str = "o:";

/// Items in the summary: gold position, silver position, desk.
const SUMMARY_ITEMS: u8 = 3;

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

/// One commodity's CR-224 `position` figures (non-void trades; 1e-4 base unit).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommodityPosition {
    /// `commodity.code`.
    pub commodity_code: String,
    /// `commodity.base_unit`.
    pub unit_code: String,
    /// Σ `trade_delivery_v.pending` over the commodity's non-void `sell` trades.
    pub sales_pending: i64,
    /// Σ `trade_delivery_v.pending` over the commodity's non-void `buy` trades.
    pub purchases_pending: i64,
}

/// The CR-224 `desk` counts for the business day `Clock::today_ist()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeskCounts {
    /// Non-void `sell` trades with `trade_day = today`.
    pub sales_count: i64,
    /// Non-void `buy` trades with `trade_day = today`.
    pub purchases_count: i64,
    /// Non-void `sell` trades with an allocation in `COMMITTED` or `BILLED` and
    /// `delivery_date <= today`, once per trade.
    pub awaiting_receipt_count: i64,
}

/// The summary a status walk starts with, read in one transaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusSummary {
    /// `commodity.code = 'gold'`.
    pub gold: CommodityPosition,
    /// `commodity.code = 'silver'`.
    pub silver: CommodityPosition,
    /// The business day's desk counts.
    pub desk: DeskCounts,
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

    /// The gold and silver positions and the desk counts, from one read.
    fn summary<'life0, 'async_trait>(&'life0 self) -> StoreFuture<'async_trait, StatusSummary>
    where
        'life0: 'async_trait,
        Self: 'async_trait;
}

/// Where a status page resumes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StatusCursor {
    /// After the n-th summary item, 1 to 3.
    Summary(u8),
    /// After this trade row; summary done.
    Trade(TradeId),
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

    /// One page of the summary items, then positions ascending by `trade_id`; each item is a JSON
    /// object text. `VALIDATION` for a limit outside 1 to 200 or a malformed cursor, before any read.
    pub async fn status(&self, page: PageReq) -> Result<Page, Error> {
        if page.limit == 0 || page.limit > MAX_LIMIT {
            return Err(Error::new(ErrorCode::Validation, "limit must be 1 to 200"));
        }
        let at = page.cursor.as_deref().map(parse_cursor).transpose()?;
        let limit = usize::from(page.limit);
        // Each entry is (item JSON, the cursor that resumes after it).
        let mut entries: Vec<(String, String)> = Vec::new();
        let after = match at {
            Some(StatusCursor::Trade(id)) => Some(id),
            at => {
                let done = match at {
                    Some(StatusCursor::Summary(n)) => n,
                    _ => 0,
                };
                let summary = self.store.summary().await?;
                let items = summary_items(&summary)?;
                for (n, item) in (1..=SUMMARY_ITEMS).zip(items).skip(usize::from(done)) {
                    entries.push((item, format!("{SUMMARY_PREFIX}{n}")));
                }
                None
            }
        };
        if entries.len() <= limit {
            // One extra row tells whether another page follows; at most 3 summary entries.
            let want = u16::try_from(limit + 1 - entries.len())
                .map_err(|_| Error::new(ErrorCode::Internal, "page size overflows"))?;
            let rows = self.store.positions(after, want).await?;
            entries.extend(
                rows.iter()
                    .map(|r| (item_json(r), format!("{CURSOR_PREFIX}{}", r.trade_id.get()))),
            );
        }
        let more = entries.len() > limit;
        entries.truncate(limit);
        let mut out = Page::default();
        out.next_cursor = if more {
            entries.last().map(|(_, c)| c.clone())
        } else {
            None
        };
        out.items = entries.into_iter().map(|(item, _)| item).collect();
        Ok(out)
    }
}

/// The cursor this reader issued; `VALIDATION` for anything else.
fn parse_cursor(cursor: &str) -> Result<StatusCursor, Error> {
    let invalid = || Error::new(ErrorCode::Validation, "malformed cursor");
    if let Some(n) = cursor.strip_prefix(SUMMARY_PREFIX) {
        return match n {
            "1" => Ok(StatusCursor::Summary(1)),
            "2" => Ok(StatusCursor::Summary(2)),
            "3" => Ok(StatusCursor::Summary(3)),
            _ => Err(invalid()),
        };
    }
    let digits = cursor.strip_prefix(CURSOR_PREFIX).ok_or_else(invalid)?;
    let id: i64 = digits.parse().map_err(|_| invalid())?;
    if id < 0 || id.to_string() != digits {
        return Err(invalid());
    }
    Ok(StatusCursor::Trade(TradeId::new(id)))
}

/// The gold position, the silver position and the desk as JSON object texts, `kind` first.
/// `remaining_nominal` overflowing i64 is `INTERNAL`.
fn summary_items(s: &StatusSummary) -> Result<[String; 3], Error> {
    Ok([
        position_json(&s.gold)?,
        position_json(&s.silver)?,
        desk_json(&s.desk),
    ])
}

fn position_json(p: &CommodityPosition) -> Result<String, Error> {
    let remaining = p
        .sales_pending
        .checked_add(p.purchases_pending)
        .ok_or_else(|| Error::new(ErrorCode::Internal, "remaining_nominal overflows i64"))?;
    let mut s = String::with_capacity(160);
    s.push_str("{\"kind\":\"position\",\"commodity_code\":");
    push_json_str(&mut s, &p.commodity_code);
    s.push_str(",\"unit_code\":");
    push_json_str(&mut s, &p.unit_code);
    for (key, v) in [
        ("remaining_nominal", remaining),
        ("sales_nominal", p.sales_pending),
        ("purchases_nominal", p.purchases_pending),
    ] {
        s.push_str(",\"");
        s.push_str(key);
        s.push_str("\":");
        push_json_str(&mut s, &e4_decimal(v));
    }
    s.push('}');
    Ok(s)
}

fn desk_json(d: &DeskCounts) -> String {
    format!(
        "{{\"kind\":\"desk\",\"awaiting_receipt_count\":{},\"sales_count\":{},\"purchases_count\":{}}}",
        d.awaiting_receipt_count, d.sales_count, d.purchases_count
    )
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

#[cfg(test)]
mod tests {
    use super::{StatusCursor, parse_cursor};
    use toolaah_ports::ErrorCode;
    use toolaah_types::TradeId;

    #[test]
    fn status_cursor_cr224_round_trip() {
        for n in 1..=3u8 {
            assert_eq!(
                parse_cursor(&format!("o:{n}")),
                Ok(StatusCursor::Summary(n))
            );
        }
        for id in [0, 7, i64::MAX] {
            assert_eq!(
                parse_cursor(&format!("p{id}")),
                Ok(StatusCursor::Trade(TradeId::new(id)))
            );
        }
    }

    #[test]
    fn status_cursor_cr224_rejects_non_canonical_and_pending_cursors() {
        for bad in [
            "o:0",
            "o:4",
            "o:01",
            "o:",
            "o:1:",
            "o:+1",
            "o:-1",
            "o:x",
            "o",
            "o1",
            "O:1",
            "p:o:1",
            "po:1",
            "p-1",
            "p01",
            "p",
            "", // Pending cursors (views::cursor) are not status cursors.
            "p:1",
            "p:0",
            "a:r",
            "a:s",
            "a:d:1",
            "a:",
            "a:x",
            "a:d:",
            "a:d:007",
            "a:d:-0",
            "a:r:1",
            "d:2026-10:1",
        ] {
            assert_eq!(
                parse_cursor(bad).map_err(|e| e.code),
                Err(ErrorCode::Validation),
                "{bad}"
            );
        }
    }
}

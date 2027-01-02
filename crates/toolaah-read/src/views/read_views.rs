//! `ReadViews`: the M26 `Read` port, with `dashboard` and `pending` paged from a `ReadStore`
//! (paths/read.yaml `limit` 1 to 200, opaque `cursor`) and `status`/`events` forwarded.
//!
//! CR-224: a `pending` walk is `rate_pending` (if any), the `delivery_ready` items by trade id,
//! `stock_import` (if any), then the `v_pending` rows by `trade_id`; each position has its own
//! cursor (`views/cursor.rs`), so every item appears once across pages.

use std::future::Future;
use std::pin::Pin;

use toolaah_ports::{Error, ErrorCode, FieldErr, Page, PageReq, Read};

use super::cursor::{self, PendingCursor};
use super::decimal::e4_decimal;
use super::json::JsonObject;
use super::store::{Attention, DashboardRow, DeliveryReadyRow, PendingRow, ReadStore};

/// `stock_import.detail` before any commodity list.
const STOCK_IMPORT_DETAIL: &str = "Old-sheet excess notes to clear";

/// Largest `limit` a page request may ask for (paths/read.yaml).
pub const MAX_LIMIT: u16 = 200;

/// The future `#[async_trait]` gives each `Read` method.
type ReadFuture<'a> = Pin<Box<dyn Future<Output = Result<Page, Error>> + Send + 'a>>;

/// `Read` over a `ReadStore` for `dashboard`/`pending` and `provider` for `status`/`events`.
pub struct ReadViews<S, P> {
    store: S,
    provider: P,
}

impl<S: ReadStore, P: Read> ReadViews<S, P> {
    /// Views over `store`, forwarding `status` and `events` to `provider`.
    pub fn new(store: S, provider: P) -> ReadViews<S, P> {
        ReadViews { store, provider }
    }

    async fn dashboard_page(&self, req: PageReq) -> Result<Page, Error> {
        let limit = check_limit(req.limit)?;
        let after = req
            .cursor
            .as_deref()
            .map(cursor::decode_dashboard)
            .transpose()?;
        let rows = self.store.dashboard_rows(after, limit + 1).await?;
        Ok(page(rows, limit, dashboard_item, |r| {
            cursor::encode_dashboard(&r.key())
        }))
    }

    async fn pending_page(&self, req: PageReq) -> Result<Page, Error> {
        let limit = check_limit(req.limit)?;
        let at = req
            .cursor
            .as_deref()
            .map(cursor::decode_pending)
            .transpose()?;
        // Each entry is (item JSON, the cursor that resumes after it).
        let mut entries: Vec<(String, String)> = Vec::new();
        let after_row = match at {
            Some(PendingCursor::Row(id)) => Some(id),
            Some(PendingCursor::AfterStock) => None,
            at => {
                let after_delivery = match at {
                    Some(PendingCursor::AfterDelivery(id)) => Some(id),
                    _ => None,
                };
                let attention = self.store.attention(after_delivery, limit + 1).await?;
                attention_entries(&attention, at.is_none(), &mut entries);
                None
            }
        };
        if entries.len() <= limit {
            let rows = self
                .store
                .pending_rows(after_row, limit + 1 - entries.len())
                .await?;
            entries.extend(
                rows.iter()
                    .map(|r| (pending_item(r), cursor::encode_pending(r.trade_id))),
            );
        }
        let more = entries.len() > limit;
        entries.truncate(limit);
        let mut page = Page::default();
        page.next_cursor = if more {
            entries.last().map(|(_, c)| c.clone())
        } else {
            None
        };
        page.items = entries.into_iter().map(|(item, _)| item).collect();
        Ok(page)
    }
}

/// Appends the attention items in walk order: `rate_pending` (only when `with_rate`, i.e. the walk
/// starts at the top), each `delivery_ready` row, then `stock_import`; a zero count has no item.
fn attention_entries(a: &Attention, with_rate: bool, out: &mut Vec<(String, String)>) {
    if with_rate && a.rate_pending_count > 0 {
        let item = JsonObject::new()
            .str("kind", "rate_pending")
            .int("booking_count", a.rate_pending_count)
            .finish();
        out.push((
            item,
            cursor::encode_pending_cursor(PendingCursor::AfterRate),
        ));
    }
    for r in &a.delivery_ready {
        let at = PendingCursor::AfterDelivery(r.trade_id);
        out.push((delivery_ready_item(r), cursor::encode_pending_cursor(at)));
    }
    if a.stock_import_count > 0 {
        let item = JsonObject::new()
            .str("kind", "stock_import")
            .int("import_count", a.stock_import_count)
            .str("detail", &stock_import_detail(&a.stock_import_commodities))
            .finish();
        out.push((
            item,
            cursor::encode_pending_cursor(PendingCursor::AfterStock),
        ));
    }
}

fn delivery_ready_item(r: &DeliveryReadyRow) -> String {
    let detail = format!(
        "{} {} {}",
        e4_decimal(r.unallocated),
        r.unit_code,
        r.commodity_code
    );
    JsonObject::new()
        .str("kind", "delivery_ready")
        .str("delivery_ref", &r.delivery_ref)
        .str("party_name", &r.party_name)
        .str("detail", &detail)
        .finish()
}

/// [`STOCK_IMPORT_DETAIL`], then `": "` and the distinct trimmed non-blank `commodities`, sorted
/// ascending and joined with `" / "`, when there is any.
fn stock_import_detail(commodities: &[String]) -> String {
    let names: std::collections::BTreeSet<&str> = commodities
        .iter()
        .map(|c| c.trim())
        .filter(|c| !c.is_empty())
        .collect();
    if names.is_empty() {
        return STOCK_IMPORT_DETAIL.to_owned();
    }
    let names: Vec<&str> = names.into_iter().collect();
    format!("{STOCK_IMPORT_DETAIL}: {}", names.join(" / "))
}

impl<S: ReadStore, P: Read> Read for ReadViews<S, P> {
    fn dashboard<'life0, 'async_trait>(&'life0 self, page: PageReq) -> ReadFuture<'async_trait>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.dashboard_page(page))
    }

    fn status<'life0, 'async_trait>(&'life0 self, page: PageReq) -> ReadFuture<'async_trait>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        self.provider.status(page)
    }

    fn pending<'life0, 'async_trait>(&'life0 self, page: PageReq) -> ReadFuture<'async_trait>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.pending_page(page))
    }

    fn events<'life0, 'async_trait>(
        &'life0 self,
        object_type: Option<String>,
        object_id: Option<i64>,
        page: PageReq,
    ) -> ReadFuture<'async_trait>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        self.provider.events(object_type, object_id, page)
    }
}

/// `limit` as a row count; 0 or above `MAX_LIMIT` is `VALIDATION`, never clamped.
fn check_limit(limit: u16) -> Result<usize, Error> {
    if limit == 0 || limit > MAX_LIMIT {
        let mut err = Error::new(ErrorCode::Validation, "limit must be 1 to 200");
        err.fields.push(FieldErr::new("limit", "1 to 200"));
        return Err(err);
    }
    Ok(usize::from(limit))
}

/// The first `limit` of `rows` as JSON items; `next_cursor` is the last item's key when a row past
/// `limit` came back.
fn page<R>(
    mut rows: Vec<R>,
    limit: usize,
    item: fn(&R) -> String,
    key: impl Fn(&R) -> String,
) -> Page {
    let more = rows.len() > limit;
    rows.truncate(limit);
    let mut page = Page::default();
    page.next_cursor = if more { rows.last().map(key) } else { None };
    page.items = rows.iter().map(item).collect();
    page
}

fn dashboard_item(r: &DashboardRow) -> String {
    JsonObject::new()
        .int("counterparty_id", r.counterparty_id)
        .str("period", &r.period)
        .int("net_qty", r.net_qty)
        .int("net_value_paise", r.net_value_paise)
        .int("unpriced_count", r.unpriced_count)
        .finish()
}

fn pending_item(r: &PendingRow) -> String {
    JsonObject::new()
        .int("trade_id", r.trade_id)
        .str("ref", &r.r#ref)
        .str("side", &r.side)
        .int("counterparty_id", r.counterparty_id)
        .int("commodity_id", r.commodity_id)
        .str("trade_day", &r.trade_day)
        .opt_str("promised_date", r.promised_date.as_deref())
        .int("qty", r.qty)
        .int("delivered_qty", r.delivered_qty)
        .int("pending", r.pending)
        .str("status", &r.status)
        .finish()
}

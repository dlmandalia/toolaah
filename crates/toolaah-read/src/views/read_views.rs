//! `ReadViews`: the M26 `Read` port, with `dashboard` and `pending` paged from a `ReadStore`
//! (paths/read.yaml `limit` 1 to 200, opaque `cursor`) and `status`/`events` forwarded.

use std::future::Future;
use std::pin::Pin;

use toolaah_ports::{Error, ErrorCode, FieldErr, Page, PageReq, Read};

use super::cursor;
use super::json::JsonObject;
use super::store::{DashboardRow, PendingRow, ReadStore};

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
        let after = req
            .cursor
            .as_deref()
            .map(cursor::decode_pending)
            .transpose()?;
        let rows = self.store.pending_rows(after, limit + 1).await?;
        Ok(page(rows, limit, pending_item, |r| {
            cursor::encode_pending(r.trade_id)
        }))
    }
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

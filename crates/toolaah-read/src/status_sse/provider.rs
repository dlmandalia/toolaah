//! `StatusProvider`: the `Read` provider `views::ReadViews` forwards `status` and `events` to.
//! `status` is `StatusReader::status`; no store serves `events` yet (evidence/CR-133/defects.md),
//! so it and the two views `ReadViews` serves itself are explicit `INTERNAL` errors.

use std::future::Future;
use std::pin::Pin;

use toolaah_ports::{Error, ErrorCode, Page, PageReq, Read};

use super::reader::{StatusReader, StatusStore};

/// The future `#[async_trait]` gives each `Read` method.
type ReadFuture<'a> = Pin<Box<dyn Future<Output = Result<Page, Error>> + Send + 'a>>;

/// `Read` serving `status` from a `StatusStore`.
#[derive(Debug)]
pub struct StatusProvider<S> {
    reader: StatusReader<S>,
}

impl<S: StatusStore> StatusProvider<S> {
    /// Provider over `store`.
    pub fn new(store: S) -> StatusProvider<S> {
        StatusProvider {
            reader: StatusReader::new(store),
        }
    }
}

/// An `INTERNAL` error with `detail`, without touching the store.
fn not_served<'a>(detail: &'static str) -> ReadFuture<'a> {
    Box::pin(std::future::ready(Err(Error::new(
        ErrorCode::Internal,
        detail,
    ))))
}

impl<S: StatusStore> Read for StatusProvider<S> {
    fn dashboard<'life0, 'async_trait>(&'life0 self, _page: PageReq) -> ReadFuture<'async_trait>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        not_served("dashboard not served by the status provider")
    }

    fn status<'life0, 'async_trait>(&'life0 self, page: PageReq) -> ReadFuture<'async_trait>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.reader.status(page))
    }

    fn pending<'life0, 'async_trait>(&'life0 self, _page: PageReq) -> ReadFuture<'async_trait>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        not_served("pending not served by the status provider")
    }

    fn events<'life0, 'async_trait>(
        &'life0 self,
        _object_type: Option<String>,
        _object_id: Option<i64>,
        _page: PageReq,
    ) -> ReadFuture<'async_trait>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        not_served("events not served")
    }
}

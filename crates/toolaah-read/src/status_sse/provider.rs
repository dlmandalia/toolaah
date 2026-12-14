//! `StatusProvider`: the `Read` provider `views::ReadViews` forwards `status` and `events` to.
//! `status` is `StatusReader::status` and `events` is `EventsReader::events` (CR-153); the two
//! views `ReadViews` serves itself are explicit `INTERNAL` errors.

use std::future::Future;
use std::pin::Pin;

use toolaah_ports::{Error, ErrorCode, Page, PageReq, Read};

use super::events::{EventStore, EventsReader};
use super::reader::{StatusReader, StatusStore};

/// The future `#[async_trait]` gives each `Read` method.
type ReadFuture<'a> = Pin<Box<dyn Future<Output = Result<Page, Error>> + Send + 'a>>;

/// `Read` serving `status` from a `StatusStore` and `events` from an `EventStore`.
#[derive(Debug)]
pub struct StatusProvider<S, E> {
    reader: StatusReader<S>,
    events: EventsReader<E>,
}

impl<S: StatusStore, E: EventStore> StatusProvider<S, E> {
    /// Provider over `status_store` and `event_store`.
    pub fn new(status_store: S, event_store: E) -> StatusProvider<S, E> {
        StatusProvider {
            reader: StatusReader::new(status_store),
            events: EventsReader::new(event_store),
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

impl<S: StatusStore, E: EventStore> Read for StatusProvider<S, E> {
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
        object_type: Option<String>,
        object_id: Option<i64>,
        page: PageReq,
    ) -> ReadFuture<'async_trait>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.events.events(object_type, object_id, page))
    }
}

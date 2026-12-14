//! `PgEventStore`: rows of the `event` ledger (contracts/sql/0010) for `status_sse::EventsReader`,
//! one READ ONLY REPEATABLE READ transaction per call (CR-153).

use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};
use toolaah_ports::Error;

use super::error::{db, limit};
use crate::pending_delivery::BEGIN_SQL;
use crate::status_sse::{EventRow, EventStore, StoreFuture};

/// Up to `$4` rows with `seq > $3` (all when NULL), `object_type = $1` and `object_id = $2` when
/// each is not NULL, by `seq`. `at` is UTC RFC 3339 with microseconds; `before` / `after` are
/// their jsonb text.
const EVENTS_SQL: &str = "SELECT seq, \
     to_char(at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') AS at, actor, source, \
     action, object_type, object_id, before::text AS before, after::text AS after, version \
     FROM event WHERE ($1::text IS NULL OR object_type = $1) \
     AND ($2::text IS NULL OR object_id = $2) AND ($3::bigint IS NULL OR seq > $3) \
     ORDER BY seq LIMIT $4";

/// `EventStore` over a pool it owns; it writes nothing.
#[derive(Clone, Debug)]
pub struct PgEventStore {
    pool: PgPool,
}

impl PgEventStore {
    /// Store over `pool`.
    pub fn new(pool: PgPool) -> PgEventStore {
        PgEventStore { pool }
    }

    async fn rows(
        &self,
        object_type: Option<String>,
        object_id: Option<String>,
        after_seq: Option<i64>,
        n: u16,
    ) -> Result<Vec<EventRow>, Error> {
        let limit = limit(n)?;
        let mut tx = self.pool.begin().await.map_err(db)?;
        sqlx::query(BEGIN_SQL).execute(&mut *tx).await.map_err(db)?;
        let rows = sqlx::query(EVENTS_SQL)
            .bind(object_type)
            .bind(object_id)
            .bind(after_seq)
            .bind(limit)
            .fetch_all(&mut *tx)
            .await
            .map_err(db)?
            .iter()
            .map(event_row)
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        tx.commit().await.map_err(db)?;
        Ok(rows)
    }
}

impl EventStore for PgEventStore {
    fn events<'life0, 'async_trait>(
        &'life0 self,
        object_type: Option<String>,
        object_id: Option<String>,
        after_seq: Option<i64>,
        limit: u16,
    ) -> StoreFuture<'async_trait, Vec<EventRow>>
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.rows(object_type, object_id, after_seq, limit))
    }
}

/// One [`EVENTS_SQL`] row.
fn event_row(r: &PgRow) -> Result<EventRow, sqlx::Error> {
    Ok(EventRow {
        seq: r.try_get("seq")?,
        at: r.try_get("at")?,
        actor: r.try_get("actor")?,
        source: r.try_get("source")?,
        action: r.try_get("action")?,
        object_type: r.try_get("object_type")?,
        object_id: r.try_get("object_id")?,
        before: r.try_get("before")?,
        after: r.try_get("after")?,
        version: r.try_get("version")?,
    })
}

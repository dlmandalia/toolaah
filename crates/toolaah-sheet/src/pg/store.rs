//! `PgCoreEvents`: `CoreEvents` over the `event` table; one plain read (see the module doc).

use sqlx::PgPool;
use toolaah_ports::WriteCtx;

use super::error::map;
use crate::rollback::{CoreEvents, RollbackEvent, SeamError};

/// Every `event` row in ascending `seq`, as `seq` and the 12 provisional text cells.
const EVENTS_SQL: &str = "SELECT seq, seq::text, to_char(at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), actor, source, action, object_type, object_id, version::text, coalesce(msg_id, ''), coalesce(reverses_seq::text, ''), coalesce(before::text, ''), coalesce(after::text, '') FROM event ORDER BY event.seq ASC";

/// `seq`, then the 12 cells in layout order.
type EventRow = (
    i64,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    String,
);

/// `CoreEvents` over Postgres.
#[derive(Clone, Debug)]
pub struct PgCoreEvents {
    pool: PgPool,
}

impl PgCoreEvents {
    /// A store reading `event` over `pool`.
    pub fn new(pool: PgPool) -> PgCoreEvents {
        PgCoreEvents { pool }
    }
}

impl CoreEvents for PgCoreEvents {
    async fn events(&self, _ctx: &WriteCtx) -> Result<Vec<RollbackEvent>, SeamError> {
        let rows: Vec<EventRow> = sqlx::query_as(EVENTS_SQL)
            .fetch_all(&self.pool)
            .await
            .map_err(map)?;
        Ok(rows.into_iter().map(event).collect())
    }
}

fn event(r: EventRow) -> RollbackEvent {
    RollbackEvent {
        seq: r.0,
        cells: vec![
            r.1, r.2, r.3, r.4, r.5, r.6, r.7, r.8, r.9, r.10, r.11, r.12,
        ],
    }
}

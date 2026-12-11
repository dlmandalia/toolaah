//! Unhanded-60s scan (txn §4; R2-5, R2-9, G7-8): every booking outbox row still `NEW` more than
//! 60 s after `created_at`, measured with `clock_timestamp()`, raises one `unhanded_60s` alert
//! (insert-once). The booking_post row stays SENDING and the outbox row is unchanged.

use std::time::Duration;

use toolaah_clock::UtcTime;

use super::super::{AlertKind, BookingPostId, BookingPostStore, BpResult, BpState};

/// Age after which a `NEW` row is unhanded.
pub const UNHANDED_AFTER: Duration = Duration::from_secs(60);

/// Runs the scan in `tx`; returns the rows that got a new alert.
pub async fn run<S: BookingPostStore>(store: &S, tx: &mut S::Txn) -> BpResult<Vec<BookingPostId>> {
    let now = store.clock_timestamp();
    let micros = i64::try_from(UNHANDED_AFTER.as_micros()).unwrap_or(i64::MAX);
    let before = UtcTime::from_unix_micros(now.unix_micros().saturating_sub(micros));
    let rows = store.unhanded(tx, before).await?;
    let mut raised = Vec::new();
    for row in rows {
        let Some(bp) = store.lock_bp(tx, row.booking_post_id).await? else {
            continue;
        };
        if bp.state != BpState::Sending {
            continue;
        }
        if store
            .raise_alert(tx, bp.id, AlertKind::Unhanded60s, now)
            .await?
        {
            raised.push(bp.id);
        }
    }
    Ok(raised)
}

/// The scan in SQL: `booking_post FOR SHARE < booking_alert`, per row in id order.
#[cfg(feature = "postgres")]
pub mod pg {
    use sqlx::{Postgres, Transaction};

    use super::super::super::{BookingPostId, BpResult};
    use super::super::db;

    /// Runs the scan in `tx`; returns the rows that got a new alert.
    pub async fn run(tx: &mut Transaction<'_, Postgres>) -> BpResult<Vec<BookingPostId>> {
        let rows: Vec<(i64,)> = sqlx::query_as(
            "SELECT DISTINCT booking_post_id FROM outbox WHERE kind = 'booking_post' \
             AND state = 'NEW' AND created_at < clock_timestamp() - interval '60 seconds' \
             ORDER BY booking_post_id",
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        let mut raised = Vec::new();
        for (id,) in rows {
            let live: Option<(i64,)> = sqlx::query_as(
                "SELECT id FROM booking_post WHERE id = $1 AND state = 'SENDING' FOR SHARE",
            )
            .bind(id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
            if live.is_some() {
                let done = sqlx::query(
                    "INSERT INTO booking_alert (booking_post_id, kind, at) \
                     VALUES ($1, 'unhanded_60s', clock_timestamp()) ON CONFLICT DO NOTHING",
                )
                .bind(id)
                .execute(&mut **tx)
                .await
                .map_err(db)?;
                if done.rows_affected() == 1 {
                    raised.push(BookingPostId::new(id));
                }
            }
        }
        Ok(raised)
    }
}

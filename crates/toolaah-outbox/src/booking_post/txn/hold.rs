//! Hold (txn §4; FR-144): CAS to HELD_UNPOSTED, then a `held` alert (insert-once) and the FR-88
//! group note inside a savepoint. An alert or note failure rolls back to the savepoint only: it never
//! blocks or undoes the hold.

use super::super::{
    AlertKind, BookingPost, BookingPostError, BookingPostStore, BpPatch, BpResult, BpState,
};

/// The FR-88 group note of a hold.
pub const NOTE: &str = "Booking not posted to the LKS group after 3 tries; held for the clerk.";

const SP: &str = "hold_alert";

/// What the hold did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub bp: BookingPost,
    /// `false` when the alert or note failed and was rolled back.
    pub alerted: bool,
}

/// CAS `SENDING -> HELD_UNPOSTED` (third fail: `auto_attempts` 3), then alert + note.
pub async fn run<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    bp: &BookingPost,
    auto_attempts: u8,
) -> BpResult<Held> {
    let mut patch = BpPatch::to(BpState::HeldUnposted);
    patch.auto_attempts = Some(auto_attempts);
    let held = store
        .cas(tx, bp.id, &[BpState::Sending], bp.version, patch)
        .await?
        .ok_or(BookingPostError::State { cur: bp.state })?;
    store.savepoint(tx, SP).await?;
    let at = store.clock_timestamp();
    let side = match store.raise_alert(tx, bp.id, AlertKind::Held, at).await {
        Ok(_) => store.insert_note(tx, bp.id, NOTE).await,
        Err(e) => Err(e),
    };
    let alerted = side.is_ok();
    if alerted {
        store.release(tx, SP).await?;
    } else {
        store.rollback_to(tx, SP).await?;
        store.release(tx, SP).await?;
    }
    Ok(Held { bp: held, alerted })
}

/// The hold in SQL: `booking_post`, then `booking_alert` and the note's `outbox` row in a savepoint.
#[cfg(feature = "postgres")]
pub mod pg {
    use sqlx::{Postgres, Transaction};

    use super::super::super::{BookingPostError, BookingPostId, BpResult, BpState};
    use super::super::db;
    use super::NOTE;

    /// CAS to HELD_UNPOSTED with `auto_attempts`; returns whether the alert and note were written.
    pub async fn run(
        tx: &mut Transaction<'_, Postgres>,
        id: BookingPostId,
        version: i32,
        auto_attempts: i16,
    ) -> BpResult<bool> {
        let cas: Option<(i32,)> = sqlx::query_as(
            "UPDATE booking_post SET state = 'HELD_UNPOSTED', auto_attempts = $3, \
             version = version + 1 WHERE id = $1 AND version = $2 AND state = 'SENDING' \
             RETURNING version",
        )
        .bind(id.get())
        .bind(version)
        .bind(auto_attempts)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        if cas.is_none() {
            return Err(BookingPostError::State {
                cur: BpState::Sending,
            });
        }
        sqlx::query("SAVEPOINT hold_alert")
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        let alert = sqlx::query(
            "INSERT INTO booking_alert (booking_post_id, kind, at) \
             VALUES ($1, 'held', clock_timestamp()) ON CONFLICT DO NOTHING",
        )
        .bind(id.get())
        .execute(&mut **tx)
        .await;
        let note = match alert {
            Ok(_) => {
                sqlx::query(
                    "INSERT INTO outbox (kind, payload) \
                     VALUES ('wa_reply', jsonb_build_object('text', $1::text, 'booking_post_id', $2))",
                )
                .bind(NOTE)
                .bind(id.get())
                .execute(&mut **tx)
                .await
            }
            Err(e) => Err(e),
        };
        match note {
            Ok(_) => {
                sqlx::query("RELEASE SAVEPOINT hold_alert")
                    .execute(&mut **tx)
                    .await
                    .map_err(db)?;
                Ok(true)
            }
            Err(_) => {
                sqlx::query("ROLLBACK TO SAVEPOINT hold_alert")
                    .execute(&mut **tx)
                    .await
                    .map_err(db)?;
                Ok(false)
            }
        }
    }
}

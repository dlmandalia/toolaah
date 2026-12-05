//! Allowlist write (txn §1 case (b); T6, R2-10): `booking_post FOR SHARE` on the live rows, then
//! `setting`. Removing `fr60_bullion_jid` while any row is live is 2015 (T6 mirror), nothing written.

use super::super::{BookingPostError, BookingPostStore, BpResult};

/// Writes a new `lks_jid_allowlist` in `tx`.
pub async fn set<S: BookingPostStore>(
    store: &S,
    tx: &mut S::Txn,
    jids: Vec<String>,
) -> BpResult<()> {
    let live = store.share_live(tx).await?;
    let (_, bullion) = store.allowlist(tx).await?;
    if !live.is_empty() && !jids.contains(&bullion) {
        return Err(BookingPostError::BullionPinned);
    }
    store.set_allowlist(tx, jids).await?;
    store.ledger_head(tx).await?;
    Ok(())
}

/// The allowlist write in SQL: `booking_post FOR SHARE < setting < ledger_head`.
#[cfg(feature = "postgres")]
pub mod pg {
    use sqlx::{Postgres, Transaction};

    use super::super::super::{BookingPostError, BpResult};
    use super::super::db;

    /// Writes a new `lks_jid_allowlist` version in `tx`, set by `user`.
    pub async fn set(
        tx: &mut Transaction<'_, Postgres>,
        jids: &[String],
        user: &str,
    ) -> BpResult<()> {
        let live: Vec<(i64,)> = sqlx::query_as(
            "SELECT id FROM booking_post WHERE state NOT IN ('POSTED', 'DROPPED') \
             ORDER BY id FOR SHARE",
        )
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        let bullion: Option<(String,)> = sqlx::query_as(
            "SELECT value #>> '{}' FROM setting WHERE key = 'fr60_bullion_jid' \
             ORDER BY ver DESC LIMIT 1",
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        let pinned = bullion.is_some_and(|(jid,)| !jids.contains(&jid));
        if !live.is_empty() && pinned {
            return Err(BookingPostError::BullionPinned);
        }
        sqlx::query(
            "SELECT ver FROM setting WHERE key = 'lks_jid_allowlist' ORDER BY ver DESC \
             LIMIT 1 FOR UPDATE",
        )
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query(
            "INSERT INTO setting (key, ver, value, set_by) SELECT 'lks_jid_allowlist', \
             COALESCE(max(ver), 0) + 1, to_jsonb($1::text[]), $2 FROM setting \
             WHERE key = 'lks_jid_allowlist'",
        )
        .bind(jids)
        .bind(user)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        sqlx::query("SELECT last_seq FROM ledger_head WHERE id = 1 FOR UPDATE")
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        Ok(())
    }
}

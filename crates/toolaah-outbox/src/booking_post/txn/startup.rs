//! Startup guard check (-data.md §2, §4; G7-4): every T1-T7 trigger must exist with
//! `pg_trigger.tgenabled = 'O'`; the first missing or disabled one is `Guard(<name>)` (2017).

use super::super::{BookingPostError, BookingPostStore, BpResult};

/// The guard triggers of contracts/sql/0205_booking_post_guards.sql (-data.md §2).
pub const GUARD_TRIGGERS: [&str; 9] = [
    "trg_outbox_bp_attempt",
    "trg_outbox_bp_no_requeue",
    "trg_outbox_bp_unknown_done",
    "trg_bp_transition",
    "trg_trade_bp_posted",
    "trg_bp_dup_vs_trade",
    "trg_setting_bullion_pin",
    "trg_outbox_bp_no_del",
    "trg_bp_no_del",
];

/// Ok when all nine triggers are present and enabled (`'O'`).
pub async fn check_guards<S: BookingPostStore>(store: &S) -> BpResult<()> {
    let found = store.triggers(&GUARD_TRIGGERS).await?;
    for name in GUARD_TRIGGERS {
        let enabled = found.iter().any(|(n, e)| n == name && *e == 'O');
        if !enabled {
            return Err(BookingPostError::Guard(name));
        }
    }
    Ok(())
}

/// The check in SQL.
#[cfg(feature = "postgres")]
pub mod pg {
    use sqlx::{Postgres, Transaction};

    use super::super::super::BpResult;
    use super::super::db;
    use super::GUARD_TRIGGERS;

    /// `(tgname, tgenabled)` for the nine guard triggers.
    pub async fn triggers(tx: &mut Transaction<'_, Postgres>) -> BpResult<Vec<(String, char)>> {
        let names: Vec<String> = GUARD_TRIGGERS.iter().map(|n| (*n).to_owned()).collect();
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT tgname::text, tgenabled::text FROM pg_trigger \
             WHERE NOT tgisinternal AND tgname = ANY($1)",
        )
        .bind(names)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        Ok(rows
            .into_iter()
            .map(|(n, e)| (n, e.chars().next().unwrap_or('D')))
            .collect())
    }
}

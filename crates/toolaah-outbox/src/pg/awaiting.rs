//! `PgAwaitingPremium`: `scheduler::AwaitingPremium` on the `trade` and `outbox` tables
//! (scheduler/mod.rs; contracts/sql/0003_trade_stock_alloc.sql, 0012_outbox.sql,
//! 0203_outbox_gate.sql; CR-137).

use async_trait::async_trait;
use sqlx::PgPool;
use toolaah_clock::UtcTime;
use toolaah_ports::{Error, Tx};
use toolaah_types::TradeId;

use super::error::map;
use crate::scheduler::{AwaitingPremium, AwaitingTrade};

/// Trades awaiting premium (not void, no premium, MCX set) with `created_at` as unix microseconds
/// and whether any `reminder` row, in any state, names the trade. `payload -> 'trade_id'` is
/// compared as jsonb, so other kinds' payloads and odd values never raise a cast error.
const LIST: &str = "SELECT t.id, t.ref, (extract(epoch FROM t.created_at) * 1000000)::bigint, \
     EXISTS (SELECT 1 FROM outbox o WHERE o.kind = 'reminder' \
     AND o.payload -> 'trade_id' = to_jsonb(t.id)) \
     FROM trade t \
     WHERE NOT t.void AND t.premium_paise IS NULL AND t.mcx_paise IS NOT NULL \
     ORDER BY t.created_at, t.id";

/// `AwaitingPremium` (scheduler/mod.rs) on Postgres over `pool`, meant to be `PgDb::reads()`.
///
/// A trade awaits premium when it is not void, `premium_paise` is null and `mcx_paise` is set
/// (contracts/sql/0003 `trade`; 02-prd-channels FR-68, FR-72). `waiting_since` is the trade's
/// `created_at`. `reminded` is true when an `outbox` row of kind `reminder`, in any state, has
/// payload `trade_id` equal to the trade's id (contracts/sql/0012, 0203; `scheduler::payload`).
///
/// The read runs on the reads pool, outside the caller's txn: `list` never uses its `Tx`, so the
/// result is not in the pass's snapshot (the author's ruling on #811; the `Tx` port has no row
/// read). `PremiumReminder::run_pass` trusts `reminded`, so two overlapping passes could both see
/// `reminded = false` and queue two reminders for one trade. That is safe only because the
/// scheduler runs one reminders pass at a time (a single scheduler worker); no lock is taken here.
#[derive(Clone, Debug)]
pub struct PgAwaitingPremium {
    pool: PgPool,
}

impl PgAwaitingPremium {
    /// Source over `pool`, the pool `PgDb::reads()` returns.
    pub fn new(pool: PgPool) -> PgAwaitingPremium {
        PgAwaitingPremium { pool }
    }
}

#[async_trait]
impl AwaitingPremium for PgAwaitingPremium {
    /// One read-only `SELECT` on the reads pool, outside the caller's txn; `_tx` is not used.
    async fn list(&self, _tx: &mut Box<dyn Tx>) -> Result<Vec<AwaitingTrade>, Error> {
        let rows: Vec<(i64, String, i64, bool)> = sqlx::query_as(LIST)
            .fetch_all(&self.pool)
            .await
            .map_err(map)?;
        Ok(rows
            .into_iter()
            .map(|(id, r#ref, created_at, reminded)| {
                AwaitingTrade::new(
                    TradeId::new(id),
                    r#ref,
                    UtcTime::from_unix_micros(created_at),
                    reminded,
                )
            })
            .collect())
    }
}

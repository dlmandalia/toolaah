//! `PgDoFactsLookup`: the read-only DO check facts over trade, allocation and bar.

use sqlx::PgPool;
use toolaah_ports::{Error, ErrorCode};
use toolaah_types::{BarId, IssuerId, Money, PartyId, Qty, TradeId, VaultId};

use super::error::map;
use crate::checks::{Allotment, DoFacts, DoFactsLookup, LogisticsFirmId, Totals, TradeFacts};

/// Issuer of every trade: main has no trade-to-issuer column (defects.md (b)).
pub const TRADE_ISSUER_SENTINEL: IssuerId = IssuerId::new(0);
/// Logistics firm of every trade: main has no logistics-firm column (defects.md (b)).
pub const LOGISTICS_FIRM_SENTINEL: LogisticsFirmId = LogisticsFirmId::new(0);

/// `DoFactsLookup` over Postgres; read-only, no row locks.
pub struct PgDoFactsLookup {
    pool: PgPool,
}

impl PgDoFactsLookup {
    /// A lookup over `pool`.
    pub fn new(pool: PgPool) -> PgDoFactsLookup {
        PgDoFactsLookup { pool }
    }
}

impl DoFactsLookup for PgDoFactsLookup {
    async fn facts(&self, trade_ids: &[TradeId], _vault_id: VaultId) -> Result<DoFacts, Error> {
        let ids: Vec<i64> = trade_ids.iter().map(|t| t.get()).collect();
        let rows: Vec<(i64, bool, i64)> = sqlx::query_as(
            "SELECT id, price_state = 'OPEN_PRICED', counterparty_id FROM trade \
             WHERE id = ANY($1) AND NOT void ORDER BY id",
        )
        .bind(ids.as_slice())
        .fetch_all(&self.pool)
        .await
        .map_err(map)?;
        let trades = rows
            .into_iter()
            .map(|(id, fixed, party)| {
                TradeFacts::new(
                    TradeId::new(id),
                    fixed,
                    TRADE_ISSUER_SENTINEL,
                    PartyId::new(party),
                    LOGISTICS_FIRM_SENTINEL,
                )
            })
            .collect();
        let bars: Vec<(i64, i64)> = sqlx::query_as(
            "SELECT b.id, b.weight FROM allocation a JOIN bar b ON b.id = a.bar_id \
             WHERE a.trade_id = ANY($1) AND a.state <> 'REVERSED' ORDER BY b.id",
        )
        .bind(ids.as_slice())
        .fetch_all(&self.pool)
        .await
        .map_err(map)?;
        let allotment = if bars.is_empty() {
            None
        } else {
            let mut qty = Qty::from_e4(0);
            for (_, weight) in &bars {
                qty = qty
                    .checked_add(Qty::from_e4(*weight))
                    .map_err(|_| Error::new(ErrorCode::Internal, "allotted weight overflow"))?;
            }
            let ids = bars.iter().map(|(id, _)| BarId::new(*id)).collect();
            // No allotment amount column on main (defects.md (c)).
            Some(Allotment::new(ids, Totals::new(qty, Money::from_paise(0))))
        };
        // No invoice link or collector columns on main: fail closed (defects.md (a), (c)).
        Ok(DoFacts::new(trades, allotment, None, None, None))
    }
}

//! `PgNightlyStore`: `NightlyStore` over the pool; one read-only statement per page (module doc).

use async_trait::async_trait;
use sqlx::PgPool;
use toolaah_ports::Error;
use toolaah_types::{CommodityId, LegalEntityId, Qty};

use super::error::map;
use super::row::count_u32;
use crate::nightly::{ExcessFigures, ExcessKey, LotFigures, NightlyStore};

/// One page of lots from `bar`: `$1` the cursor (NULL for the first page), `$2` the limit. Keys
/// compare and sort byte-wise (`COLLATE "C"`).
const LOTS_PAGE_SQL: &str = "SELECT lot, count(*)::bigint, sum(weight)::bigint, min(seq), max(seq) FROM bar WHERE $1::text IS NULL OR lot COLLATE \"C\" > $1::text GROUP BY lot ORDER BY lot COLLATE \"C\" LIMIT $2";

/// One page of excess pairs: the full outer join of the `excess_entry` balance and the excess of
/// live allocations (`bar.weight - coalesce(package_qty, 0)`, keyed by the trade counterparty's
/// legal entity and the bar's commodity). `$1, $2` the cursor (NULL for the first page), `$3` the
/// limit.
const EXCESS_PAGE_SQL: &str = "SELECT le, c, bal, ex FROM (SELECT coalesce(l.le, a.le) AS le, coalesce(l.c, a.c) AS c, coalesce(l.bal, 0)::bigint AS bal, coalesce(a.ex, 0)::bigint AS ex FROM (SELECT legal_entity_id AS le, commodity_id AS c, sum(qty_delta) AS bal FROM excess_entry GROUP BY legal_entity_id, commodity_id) l FULL OUTER JOIN (SELECT p.legal_entity_id AS le, b.commodity_id AS c, sum(b.weight - coalesce(al.package_qty, 0)) AS ex FROM allocation al JOIN bar b ON b.id = al.bar_id JOIN trade t ON t.id = al.trade_id JOIN party p ON p.id = t.counterparty_id WHERE al.state NOT IN ('REVERSED', 'PREVIEW') GROUP BY p.legal_entity_id, b.commodity_id) a ON a.le = l.le AND a.c = l.c) x WHERE $1::bigint IS NULL OR (le, c) > ($1::bigint, $2::bigint) ORDER BY le, c LIMIT $3";

/// `lot, count, weight_sum, min_seq, max_seq`.
type LotRow = (String, i64, i64, Option<i32>, Option<i32>);
/// `legal_entity_id, commodity_id, ledger_balance, from_allocations`.
type ExcessRow = (i64, i64, i64, i64);

/// `NightlyStore` over Postgres; reads only.
#[derive(Clone, Debug)]
pub struct PgNightlyStore {
    pool: PgPool,
}

impl PgNightlyStore {
    /// A store over `pool`.
    pub fn new(pool: PgPool) -> PgNightlyStore {
        PgNightlyStore { pool }
    }
}

#[async_trait]
impl NightlyStore for PgNightlyStore {
    async fn lots_after(&self, after: Option<&str>, limit: u32) -> Result<Vec<LotFigures>, Error> {
        let rows: Vec<LotRow> = sqlx::query_as(LOTS_PAGE_SQL)
            .bind(after)
            .bind(i64::from(limit))
            .fetch_all(&self.pool)
            .await
            .map_err(map)?;
        rows.into_iter()
            .map(|(lot, count, weight, min_seq, max_seq)| {
                let bar_count = count_u32(count)?;
                let bar_weight = Qty::from_e4(weight);
                // The schema has no receipt recorded count or weight (sql/0003 `receipt`), so the
                // recorded figures mirror the DB figures and only the seq 1..n rule can fail
                // (evidence/CR-130/defects.md).
                Ok(LotFigures {
                    lot,
                    recorded_count: bar_count,
                    recorded_weight: bar_weight,
                    bar_count,
                    bar_weight,
                    min_seq,
                    max_seq,
                })
            })
            .collect()
    }

    async fn excess_after(
        &self,
        after: Option<ExcessKey>,
        limit: u32,
    ) -> Result<Vec<ExcessFigures>, Error> {
        let rows: Vec<ExcessRow> = sqlx::query_as(EXCESS_PAGE_SQL)
            .bind(after.map(|k| k.legal_entity_id.get()))
            .bind(after.map(|k| k.commodity_id.get()))
            .bind(i64::from(limit))
            .fetch_all(&self.pool)
            .await
            .map_err(map)?;
        Ok(rows
            .into_iter()
            .map(|(le, c, ledger, allocations)| ExcessFigures {
                legal_entity_id: LegalEntityId::new(le),
                commodity_id: CommodityId::new(c),
                ledger_balance: Qty::from_e4(ledger),
                from_allocations: Qty::from_e4(allocations),
            })
            .collect())
    }
}

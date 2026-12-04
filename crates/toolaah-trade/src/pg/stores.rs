//! The Postgres `CreateStore`, `TotalMoreStore` and `FixCancelStore` (sql/0003 `trade`).

use async_trait::async_trait;
use sqlx::Row;
use toolaah_ports::{Error, ErrorCode, Trade, TradeCreate};
use toolaah_types::{Qty, TradeId, Version};

use super::error::{map, validation};
use super::rows::{READ_DELIVERY_SQL, READ_SQL, fetch, trade_row};
use super::write::{Change, Outcome, Writer};
use crate::create::{CreateStore, CreatedRow, NewTrade, resolve};
use crate::fix_cancel::{
    CancelPlan, Dependent, FixCancelStore, FixCancelView, FixLineRec, WriteOutcome,
};
use crate::total_more::{SetQty, StoredTrade, TotalMoreStore};
use toolaah_ports::ReallotState;

/// Live dependents of a trade: unreversed allocations, receipts and notes (via `settlement`).
const DEPENDENTS_SQL: &str = "SELECT kind, id FROM ( \
     SELECT 'allocation' AS kind, a.id FROM allocation a \
     WHERE a.trade_id = $1 AND a.state <> 'REVERSED' \
     UNION ALL SELECT 'receipt', r.id FROM receipt r WHERE r.trade_id = $1 \
     UNION ALL SELECT 'note', n.id FROM note n JOIN settlement s ON s.id = n.settlement_id \
     WHERE s.trade_id = $1) d ORDER BY kind, id";

/// `CreateStore` on Postgres; built by `PgTrade::create_store`.
pub struct PgCreateStore {
    pub(super) w: Writer,
}

#[async_trait]
impl CreateStore for PgCreateStore {
    async fn insert(&self, row: NewTrade) -> Result<CreatedRow, Error> {
        let t = self
            .w
            .insert(
                &row.body,
                row.price_state,
                row.source,
                row.src_msg_id.as_deref(),
                "trade.create",
            )
            .await?;
        Ok(CreatedRow {
            id: t.id,
            r#ref: t.r#ref,
            version: t.version,
            reallot_state: t.reallot_state,
        })
    }
}

/// `TotalMoreStore` on Postgres; built by `PgTrade::total_more_store`.
pub struct PgTotalMoreStore {
    pub(super) w: Writer,
}

#[async_trait]
impl TotalMoreStore for PgTotalMoreStore {
    async fn read(&self, id: TradeId) -> Result<Option<StoredTrade>, Error> {
        Ok(self.w.read(READ_SQL, id).await?.map(|r| StoredTrade {
            trade: r.trade,
            void: r.void,
            package_qty: r.package_qty,
        }))
    }

    async fn set_qty(
        &self,
        id: TradeId,
        expected: Version,
        qty: Qty,
        peti: u32,
    ) -> Result<SetQty, Error> {
        match self
            .w
            .update(id, expected, "trade.total", None, Change::Qty { qty, peti })
            .await?
        {
            Outcome::Written(t) => Ok(SetQty::Updated(t)),
            Outcome::Missing | Outcome::Stale => Ok(SetQty::Stale),
        }
    }

    async fn insert(&self, body: TradeCreate) -> Result<Trade, Error> {
        let (trade_type, price_state) = resolve(&body);
        let mut body = body;
        body.trade_type = trade_type;
        let ctx = &self.w.ctx;
        self.w
            .insert(
                &body,
                price_state,
                ctx.source,
                ctx.msg_id.as_deref(),
                "trade.more",
            )
            .await
    }
}

/// `FixCancelStore` on Postgres, whole fix and whole cancel only; built by
/// `PgTrade::fix_cancel_store`.
pub struct PgFixCancelStore {
    pub(super) w: Writer,
}

impl FixCancelStore for PgFixCancelStore {
    async fn read(&self, id: TradeId) -> Result<Option<FixCancelView>, Error> {
        let pool = &self.w.h.pool;
        let Some(row) = fetch(pool, READ_DELIVERY_SQL, id).await? else {
            return Ok(None);
        };
        let t = trade_row(&row, ReallotState::Done)?;
        let delivered = row.try_get::<i64, _>("delivered_qty").map_err(map)?;
        let deps: Vec<(String, i64)> = sqlx::query_as(DEPENDENTS_SQL)
            .bind(id.get())
            .fetch_all(pool)
            .await
            .map_err(map)?;
        Ok(Some(FixCancelView {
            trade: t.trade,
            void: t.void,
            priced: t.priced,
            qty_packages: t.qty_packages,
            fixed_peti: 0,
            delivered_qty: Qty::from_e4(delivered),
            cancelled_qty: Qty::from_e4(0),
            dependents: deps
                .into_iter()
                .map(|(kind, id)| Dependent {
                    kind,
                    id,
                    created_seq: id,
                })
                .collect(),
        }))
    }

    async fn write_fix(
        &self,
        id: TradeId,
        expected: Version,
        lines: Vec<FixLineRec>,
        fully_priced: bool,
    ) -> Result<WriteOutcome, Error> {
        let [line] = lines.as_slice() else {
            return Err(validation("lines", "part_fix_unsupported"));
        };
        if !fully_priced {
            return Err(validation("lines", "part_fix_unsupported"));
        }
        let change = Change::Fix {
            mcx: line.mcx_paise,
        };
        outcome(
            self.w
                .update(id, expected, "trade.fix", None, change)
                .await?,
        )
    }

    async fn write_cancel(
        &self,
        id: TradeId,
        expected: Version,
        plan: CancelPlan,
    ) -> Result<WriteOutcome, Error> {
        if !plan.void {
            return Err(Error::new(
                ErrorCode::ReleasedLocked,
                "part cancel is not supported: part of the trade is delivered or cancelled",
            ));
        }
        if !plan.unwind.is_empty() {
            return Err(validation("id", "has_dependents"));
        }
        outcome(
            self.w
                .update(id, expected, "trade.cancel", None, Change::Cancel)
                .await?,
        )
    }
}

fn outcome(o: Outcome) -> Result<WriteOutcome, Error> {
    match o {
        Outcome::Written(t) => Ok(WriteOutcome::Written(*t)),
        Outcome::Missing | Outcome::Stale => Ok(WriteOutcome::Stale),
    }
}

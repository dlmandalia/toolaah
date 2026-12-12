//! The Postgres `CutStore` (CR-122; sql/0003 `trade`, `allocation`, `bar`; 0216 `trade_delivery_v`).
//!
//! Every write and every lock runs in the caller's `Tx`. The `Tx` port returns only a row count or
//! one `bigint`, so the snapshot is read through the pool after the locks, as `toolaah-notes`'
//! `PgNoteStore` / `PgSettleStore` do. Invariant: `cut_qty` reads it before this txn writes `trade`
//! or `allocation`, so under READ COMMITTED the committed rows are the rows under the locks.

use std::borrow::Cow;

use sqlx::{PgPool, Row};
use toolaah_ports::{Error, ErrorCode, Param, Tx};
use toolaah_types::{AllocationId, Qty, TradeId, Version};

use super::error::{internal, map_fixed};
use crate::cut_qty::{
    AllocRow, AllocState, CutSnapshot, CutStore, LOCK_ALLOCATIONS_SQL,
    REVERSE_ALLOCATIONS_TEXT_SQL, SNAPSHOT_ALLOCATIONS_SQL,
};

/// Version-checked qty-down; no row is a stale version or a missing trade.
const SET_TRADE_QTY_SQL: &str = "UPDATE trade SET qty = $3, version = version + 1, \
     updated_at = now() WHERE id = $1 AND version = $2 RETURNING version::bigint";

/// Tells a missing trade from a stale version after [`SET_TRADE_QTY_SQL`] updated no row.
const TRADE_EXISTS_SQL: &str = "SELECT id FROM trade WHERE id = $1";

/// `CutStore` on Postgres; the pool serves only the snapshot read.
#[derive(Clone)]
pub struct PgCutStore {
    pool: PgPool,
}

impl PgCutStore {
    /// Store over `pool`.
    pub fn new(pool: PgPool) -> PgCutStore {
        PgCutStore { pool }
    }
}

impl CutStore for PgCutStore {
    /// `allocation FOR UPDATE` in id order in `tx` (the caller holds `trade`), then the snapshot
    /// through the pool. No locked row means no trade: `NOT_FOUND`, nothing else read.
    async fn lock_allocations(
        &self,
        tx: &mut Box<dyn Tx>,
        trade: TradeId,
    ) -> Result<CutSnapshot, Error> {
        let locked = tx
            .execute(LOCK_ALLOCATIONS_SQL, &[Param::I64(trade.get())])
            .await?;
        if locked == 0 {
            return Err(not_found());
        }
        let rows = sqlx::query(SNAPSHOT_ALLOCATIONS_SQL)
            .bind(trade.get())
            .fetch_all(&self.pool)
            .await
            .map_err(map_fixed)?;
        let first = rows
            .first()
            .ok_or_else(|| internal("locked trade not visible"))?;
        let get_i64 = |row: &sqlx::postgres::PgRow, i: usize| -> Result<i64, Error> {
            row.try_get::<i64, _>(i).map_err(map_fixed)
        };
        let mut snap = CutSnapshot {
            qty: Qty::from_e4(get_i64(first, 0)?),
            version: Version::new(first.try_get::<i32, _>(1).map_err(map_fixed)?),
            delivered_qty: Qty::from_e4(get_i64(first, 2)?),
            delivered_peti: get_i64(first, 3)?,
            rows: Vec::with_capacity(rows.len()),
        };
        for row in &rows {
            let Some(id) = row.try_get::<Option<i64>, _>(4).map_err(map_fixed)? else {
                continue;
            };
            let state: String = row.try_get(5).map_err(map_fixed)?;
            snap.rows.push(AllocRow {
                id: AllocationId::new(id),
                state: alloc_state(&state)?,
                weight: Qty::from_e4(get_i64(row, 6)?),
            });
        }
        Ok(snap)
    }

    async fn reverse_allocations(
        &self,
        tx: &mut Box<dyn Tx>,
        ids: &[AllocationId],
    ) -> Result<u64, Error> {
        let list = ids
            .iter()
            .map(|id| id.get().to_string())
            .collect::<Vec<_>>()
            .join(",");
        tx.execute(
            REVERSE_ALLOCATIONS_TEXT_SQL,
            &[Param::Text(Cow::Owned(list))],
        )
        .await
    }

    async fn set_trade_qty(
        &self,
        tx: &mut Box<dyn Tx>,
        trade: TradeId,
        expected: Version,
        qty: Qty,
    ) -> Result<Version, Error> {
        let params = [
            Param::I64(trade.get()),
            Param::I64(i64::from(expected.get())),
            Param::I64(qty.e4()),
        ];
        if let Some(v) = tx.fetch_i64(SET_TRADE_QTY_SQL, &params).await? {
            let v = i32::try_from(v).map_err(|_| internal("trade version out of range"))?;
            return Ok(Version::new(v));
        }
        match tx
            .fetch_i64(TRADE_EXISTS_SQL, &[Param::I64(trade.get())])
            .await?
        {
            Some(_) => Err(Error::new(
                ErrorCode::VersionStale,
                "trade version is stale",
            )),
            None => Err(not_found()),
        }
    }
}

/// `allocation.state` text (sql/0003); anything else is `INTERNAL`.
fn alloc_state(text: &str) -> Result<AllocState, Error> {
    match text {
        "PREVIEW" => Ok(AllocState::Preview),
        "COMMITTED" => Ok(AllocState::Committed),
        "BILLED" => Ok(AllocState::Billed),
        "RELEASED" => Ok(AllocState::Released),
        "RECEIVED" => Ok(AllocState::Received),
        "REVERSED" => Ok(AllocState::Reversed),
        _ => Err(internal("unknown allocation state")),
    }
}

fn not_found() -> Error {
    Error::new(ErrorCode::NotFound, "no such trade")
}

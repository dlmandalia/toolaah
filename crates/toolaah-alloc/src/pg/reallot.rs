//! `PgReallotStore`: the re-allot snapshot from the pool and `apply` in one sqlx txn of its own
//! (spec R7, R8). No `Tx` crosses the `ReallotStore` seam.

use std::sync::Arc;

use sqlx::{PgConnection, PgPool};
use toolaah_ports::{
    Clock, Error, ErrorCode, Plan, PlanLine, ReallotState, Side, SolveBar, SolveInput, SolveTrade,
};
use toolaah_types::{AllocationId, BarId, LegalEntityId, Qty, TradeId, Version};

use super::cap::{SOLVER_MAX_BARS, cap_bars};
use super::error::{internal, map};
use super::row::{date_text, parse_date, price_state, side};
use crate::reallot::{ApplyOutcome, ReadSet, ReallotStore, RowRef, Snapshot};

/// The trade, its counterparty's legal co, its commodity's base unit and its `promised_date`
/// (`NULL` is HOLD).
const TRADE: &str = "SELECT t.id, t.side, p.legal_entity_id, \
     to_char(t.trade_day, 'YYYY-MM-DD'), t.serial, t.qty, t.price_state, t.version, \
     t.commodity_id, c.base_unit, to_char(t.promised_date, 'YYYY-MM-DD') \
     FROM trade t \
     JOIN party p ON p.id = t.counterparty_id \
     JOIN commodity c ON c.id = t.commodity_id \
     WHERE t.id = $1";

/// Live allocations of trade `$1` with their bar.
const LIVE: &str = "SELECT a.id, a.bar_id, a.pinned, a.state, a.version, b.weight, b.version \
     FROM allocation a \
     JOIN bar b ON b.id = a.bar_id \
     WHERE a.trade_id = $1 AND a.state <> 'REVERSED' \
     ORDER BY a.bar_id";

/// Bars of commodity `$1` with no live allocation.
const FREE_BARS: &str = "SELECT b.id, b.weight, b.version \
     FROM bar b \
     WHERE b.commodity_id = $1 AND NOT EXISTS \
     (SELECT 1 FROM allocation a WHERE a.bar_id = b.id AND a.state <> 'REVERSED') \
     ORDER BY b.id";

/// `reallot_state` has no column: PENDING while a `reallot` outbox row for this trade at or above
/// version `$2` is not yet done.
const PENDING: &str = "SELECT EXISTS (SELECT 1 FROM outbox \
     WHERE kind = 'reallot' AND state IN ('NEW', 'CLAIMED') \
     AND (payload->>'trade_id')::bigint = $1 AND (payload->>'version')::int >= $2)";

const BEGIN: &str = "BEGIN ISOLATION LEVEL READ COMMITTED";
/// Outbox-class statements use `lock_timeout` 1 s (04-lld/00-contracts-db-ledger.md §3).
const LOCK_TIMEOUT: &str = "SELECT set_config('lock_timeout', '1000ms', true)";

/// Lock order step 1: the trade.
const LOCK_TRADE: &str = "SELECT version FROM trade WHERE id = $1 FOR UPDATE";
/// Lock order step 2: the read-set bars, by id.
const LOCK_BARS: &str = "SELECT id, version FROM bar WHERE id = ANY($1) ORDER BY id FOR SHARE";
/// Lock order step 3: the read-set allocations and the trade's live allocations, by id.
const LOCK_ALLOCATIONS: &str = "SELECT id, version, bar_id, trade_id, pinned, state \
     FROM allocation \
     WHERE id = ANY($1) OR (trade_id = $2 AND state <> 'REVERSED') \
     ORDER BY id FOR UPDATE";

const REVERSE: &str = "UPDATE allocation \
     SET state = 'REVERSED', version = version + 1, updated_at = now() \
     WHERE id = ANY($1)";

/// One `COMMITTED` row stamped from the bar's commodity (CR-036); `None` back is a live-bar clash.
const INSERT: &str = "INSERT INTO allocation \
     (bar_id, trade_id, state, pinned, delivery_date, package_qty) \
     VALUES ($1, $2, 'COMMITTED', $3, $4::date, \
     (SELECT c.package_qty FROM bar b JOIN commodity c ON c.id = b.commodity_id WHERE b.id = $1)) \
     ON CONFLICT (bar_id) WHERE state <> 'REVERSED' DO NOTHING RETURNING id";

const BUMP_TRADE: &str = "UPDATE trade SET version = version + 1, updated_at = now() WHERE id = $1";

type TradeRow = (
    i64,
    String,
    i64,
    String,
    i32,
    i64,
    String,
    i32,
    i64,
    String,
    Option<String>,
);
type LiveRow = (i64, i64, bool, String, i32, i64, i32);
type FreeRow = (i64, i64, i32);
type LockedAlloc = (i64, i32, i64, i64, bool, String);

/// A snapshot plus what `impact` also needs.
pub(crate) struct Read {
    /// What `ReallotStore::snapshot` returns.
    pub(crate) snapshot: Snapshot,
    /// The trade's live allocations, by `bar_id`.
    pub(crate) live: Vec<PlanLine>,
    /// The commodity's `base_unit`, the unit of `SolveTrade::qty`.
    pub(crate) base_unit: String,
}

/// The derived `reallot_state` of trade `id` at `version` by the [`PENDING`] rule. The re-allot
/// snapshot and the API trade reader (`wire/trades.rs`, CR-189) share this one rule.
pub async fn reallot_state(
    pool: &PgPool,
    id: TradeId,
    version: Version,
) -> Result<ReallotState, Error> {
    let pending: bool = sqlx::query_scalar(PENDING)
        .bind(id.get())
        .bind(version.get())
        .fetch_one(pool)
        .await
        .map_err(map)?;
    Ok(if pending {
        ReallotState::Pending
    } else {
        ReallotState::Done
    })
}

/// Postgres `ReallotStore` over a pool; `apply` dates new rows with `Clock::today_ist`.
#[derive(Clone)]
pub struct PgReallotStore {
    pool: PgPool,
    clock: Arc<dyn Clock>,
}

impl PgReallotStore {
    /// Builds the store over `pool` and the clock port.
    pub fn new(pool: PgPool, clock: Arc<dyn Clock>) -> PgReallotStore {
        PgReallotStore { pool, clock }
    }

    /// Reads the snapshot of `trade_id` from the pool; `NOT_FOUND` for an unknown trade.
    pub(crate) async fn read(&self, trade_id: TradeId) -> Result<Read, Error> {
        let trade: Option<TradeRow> = sqlx::query_as(TRADE)
            .bind(trade_id.get())
            .fetch_optional(&self.pool)
            .await
            .map_err(map)?;
        let Some(t) = trade else {
            return Err(Error::new(ErrorCode::NotFound, "trade not found"));
        };
        let live: Vec<LiveRow> = sqlx::query_as(LIVE)
            .bind(t.0)
            .fetch_all(&self.pool)
            .await
            .map_err(map)?;
        let free: Vec<FreeRow> = sqlx::query_as(FREE_BARS)
            .bind(t.8)
            .fetch_all(&self.pool)
            .await
            .map_err(map)?;

        let id = TradeId::new(t.0);
        let version = Version::new(t.7);
        let state = reallot_state(&self.pool, id, version).await?;
        let trade_side = side(&t.1)?;
        // FR-124 (CR-189): `Reallot` applies `future_gate::is_due` to a sale's date.
        let sale_promised_date = if trade_side == Side::Sell {
            Some(t.10.as_deref().map(parse_date).transpose()?)
        } else {
            None
        };
        let mut input = SolveInput::default();
        input.trades.push(SolveTrade::new(
            id,
            trade_side,
            LegalEntityId::new(t.2),
            parse_date(&t.3)?,
            t.4,
            Qty::from_e4(t.5),
            price_state(&t.6)?,
        ));
        // Own non-pinned COMMITTED bars and the pinned bars are kept (M11 keeps a pin only when its
        // bar is in `bars`); free bars fill the places left under the M11 limit.
        let mut kept: Vec<FreeRow> = Vec::with_capacity(live.len());
        let mut allocations: Vec<(i64, i32)> = Vec::with_capacity(live.len());
        let mut current = Vec::with_capacity(live.len());
        for (alloc, bar, pinned, state, alloc_version, weight, bar_version) in &live {
            let line = PlanLine::new(BarId::new(*bar), id, *pinned);
            let locked = matches!(state.as_str(), "BILLED" | "RELEASED" | "RECEIVED");
            if *pinned || locked {
                input.pins.push(line);
            }
            if *pinned || locked || state == "COMMITTED" {
                kept.push((*bar, *weight, *bar_version));
            }
            allocations.push((*alloc, *alloc_version));
            current.push(line);
        }
        let (bars, bar_cap) = cap_bars(kept, free, SOLVER_MAX_BARS, |b| b.0);
        allocations.sort_unstable_by_key(|a| a.0);

        let mut rows = Vec::with_capacity(1 + bars.len() + allocations.len());
        rows.push((RowRef::Trade(id), version));
        for &(bar, weight, bar_version) in &bars {
            input
                .bars
                .push(SolveBar::new(BarId::new(bar), Qty::from_e4(weight)));
            rows.push((RowRef::Bar(BarId::new(bar)), Version::new(bar_version)));
        }
        for &(alloc, alloc_version) in &allocations {
            rows.push((
                RowRef::Allocation(AllocationId::new(alloc)),
                Version::new(alloc_version),
            ));
        }
        Ok(Read {
            snapshot: Snapshot {
                input,
                version,
                state,
                read_set: ReadSet { rows },
                bar_cap,
                sale_promised_date,
            },
            live: current,
            base_unit: t.9,
        })
    }

    /// Steps 1-7 of `apply` on the open txn; the caller commits only on `Applied`. A plan line for
    /// another trade is `VALIDATION` before any lock or write.
    async fn locked_apply(
        &self,
        conn: &mut PgConnection,
        trade_id: TradeId,
        version: Version,
        read_set: &ReadSet,
        plan: &Plan,
    ) -> Result<ApplyOutcome, Error> {
        let mut want_bars: Vec<(i64, i32)> = Vec::new();
        let mut want_allocs: Vec<(i64, i32)> = Vec::new();
        let mut want_trade: Option<i32> = None;
        for &(row, v) in &read_set.rows {
            match row {
                RowRef::Trade(t) if t == trade_id => want_trade = Some(v.get()),
                RowRef::Trade(_) => return Err(internal("read set names another trade")),
                RowRef::Bar(b) => want_bars.push((b.get(), v.get())),
                RowRef::Allocation(a) => want_allocs.push((a.get(), v.get())),
            }
        }
        // Only `trade_id` is locked and version-checked, so every line, held bar or not, must be its.
        if plan.lines.iter().any(|l| l.trade_id != trade_id) {
            return Err(Error::new(
                ErrorCode::Validation,
                "plan line names another trade",
            ));
        }
        let bar_ids: Vec<i64> = want_bars.iter().map(|b| b.0).collect();
        let alloc_ids: Vec<i64> = want_allocs.iter().map(|a| a.0).collect();

        // 1-3: trade, then bars, then allocations (contracts/sql/lock_order.txt).
        let current: Option<i32> = sqlx::query_scalar(LOCK_TRADE)
            .bind(trade_id.get())
            .fetch_optional(&mut *conn)
            .await
            .map_err(map)?;
        let bars: Vec<(i64, i32)> = sqlx::query_as(LOCK_BARS)
            .bind(&bar_ids)
            .fetch_all(&mut *conn)
            .await
            .map_err(map)?;
        let allocs: Vec<LockedAlloc> = sqlx::query_as(LOCK_ALLOCATIONS)
            .bind(&alloc_ids)
            .bind(trade_id.get())
            .fetch_all(&mut *conn)
            .await
            .map_err(map)?;

        // 4: every version as read, and no live allocation of the trade the snapshot missed.
        let live: Vec<&LockedAlloc> = allocs
            .iter()
            .filter(|a| a.3 == trade_id.get() && a.5 != "REVERSED")
            .collect();
        let stale = current != Some(version.get())
            || want_trade.is_some_and(|v| Some(v) != current)
            || want_bars.iter().any(|w| !bars.contains(w))
            || want_allocs
                .iter()
                .any(|w| !allocs.iter().any(|a| (a.0, a.1) == *w))
            || live.iter().any(|a| !want_allocs.iter().any(|w| w.0 == a.0));
        if stale {
            return Ok(ApplyOutcome::Stale);
        }

        // 5: reverse the live non-pinned COMMITTED rows the plan dropped.
        let in_plan = |bar: i64| plan.lines.iter().any(|l| l.bar_id.get() == bar);
        let mut reverse: Vec<i64> = Vec::new();
        for a in &live {
            if a.4 || in_plan(a.2) {
                continue;
            }
            match a.5.as_str() {
                "COMMITTED" => reverse.push(a.0),
                "BILLED" | "RELEASED" | "RECEIVED" => {
                    return Err(Error::new(
                        ErrorCode::ReleasedLocked,
                        "re-allot would move a billed or released bar",
                    ));
                }
                _ => {}
            }
        }
        if !reverse.is_empty() {
            sqlx::query(REVERSE)
                .bind(&reverse)
                .execute(&mut *conn)
                .await
                .map_err(map)?;
        }

        // 6: insert the plan lines whose bar this trade does not hold yet, by bar id.
        let date = date_text(self.clock.today_ist());
        let mut lines: Vec<&PlanLine> = plan
            .lines
            .iter()
            .filter(|l| !live.iter().any(|a| a.2 == l.bar_id.get()))
            .collect();
        lines.sort_unstable_by_key(|l| l.bar_id);
        for l in lines {
            let id: Option<i64> = sqlx::query_scalar(INSERT)
                .bind(l.bar_id.get())
                .bind(l.trade_id.get())
                .bind(l.pinned)
                .bind(&date)
                .fetch_optional(&mut *conn)
                .await
                .map_err(map)?;
            if id.is_none() {
                return Err(Error::new(
                    ErrorCode::BarAllocated,
                    "bar already has a live allocation",
                ));
            }
        }

        // 7: the version bump that also flips the derived state to DONE.
        sqlx::query(BUMP_TRADE)
            .bind(trade_id.get())
            .execute(&mut *conn)
            .await
            .map_err(map)?;
        Ok(ApplyOutcome::Applied)
    }
}

impl ReallotStore for PgReallotStore {
    async fn snapshot(&self, trade_id: TradeId) -> Result<Snapshot, Error> {
        Ok(self.read(trade_id).await?.snapshot)
    }

    async fn apply(
        &self,
        trade_id: TradeId,
        version: Version,
        read_set: &ReadSet,
        plan: &Plan,
    ) -> Result<ApplyOutcome, Error> {
        let mut tx = self.pool.begin_with(BEGIN).await.map_err(map)?;
        sqlx::query(LOCK_TIMEOUT)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        let outcome = self
            .locked_apply(&mut tx, trade_id, version, read_set, plan)
            .await;
        match outcome {
            Ok(ApplyOutcome::Applied) => {
                tx.commit().await.map_err(map)?;
                Ok(ApplyOutcome::Applied)
            }
            other => {
                tx.rollback().await.map_err(map)?;
                other
            }
        }
    }
}

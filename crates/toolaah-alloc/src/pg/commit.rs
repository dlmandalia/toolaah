//! `PgCommitStore`: the commit step's `snapshot` read from the pool and its `save` through the
//! `Tx` port (spec R4, R5).

use async_trait::async_trait;
use sqlx::PgPool;
use toolaah_ports::{
    AllotRun, Error, ErrorCode, Param, PlanLine, SolveBar, SolveInput, SolveTrade, Tx,
};
use toolaah_types::{AllocationId, BarId, CommodityId, LegalEntityId, Qty, TradeId, Version};

use super::cap::{SOLVER_MAX_BARS, cap_bars};
use super::error::map;
use super::row::{date_text, parse_date, price_state, side};
use crate::commit::{
    BarMeta, CommitStore, NewAllocation, RunSnapshot, SavedAllocation, TradeVersion,
};

/// Sell trades of `$1` that pass G13 on the run date `$2`; HOLD has no `promised_date` and fails
/// `<=`. A sale due later is not a candidate; when none is, `NOT_DUE_UNTIL` looks for one. In both,
/// the `trade_open_sell_v` (0227) term only narrows the scan to open sells by `trade_pkey` (CR-199).
const CANDIDATES: &str = "SELECT t.id, t.side, p.legal_entity_id, \
     to_char(t.trade_day, 'YYYY-MM-DD'), t.serial, t.qty, t.price_state, t.version, t.commodity_id \
     FROM trade t \
     JOIN trade_delivery_v v ON v.trade_id = t.id \
     JOIN party p ON p.id = t.counterparty_id \
     WHERE t.id = ANY (ARRAY(SELECT trade_id FROM trade_open_sell_v)) \
     AND t.counterparty_id = $1 AND t.side = 'sell' AND NOT t.void AND v.pending > 0 \
     AND v.status IN ('OPEN', 'PART_DELIVERED') AND t.promised_date <= $2::date \
     ORDER BY t.id";

/// FR-124 (CR-161): earliest `promised_date` of `$1`'s open sell trades due after the run date
/// `$2`, read only when `CANDIDATES` is empty; HOLD has no `promised_date` and fails `>`.
const NOT_DUE_UNTIL: &str = "SELECT to_char(min(t.promised_date), 'YYYY-MM-DD') \
     FROM trade t \
     JOIN trade_delivery_v v ON v.trade_id = t.id \
     WHERE t.id = ANY (ARRAY(SELECT trade_id FROM trade_open_sell_v)) \
     AND t.counterparty_id = $1 AND t.side = 'sell' AND NOT t.void AND v.pending > 0 \
     AND v.status IN ('OPEN', 'PART_DELIVERED') AND t.promised_date > $2::date";

/// Live allocations of the candidate trades `$1`, with their bar and its commodity's package.
const PINS: &str = "SELECT a.bar_id, a.trade_id, a.pinned, b.weight, b.commodity_id, c.package_qty \
     FROM allocation a \
     JOIN bar b ON b.id = a.bar_id \
     JOIN commodity c ON c.id = b.commodity_id \
     WHERE a.trade_id = ANY($1) AND a.state <> 'REVERSED' \
     ORDER BY a.bar_id";

/// Bars of commodity `$1` with no live allocation.
const FREE_BARS: &str = "SELECT b.id, b.weight, b.commodity_id, c.package_qty \
     FROM bar b \
     JOIN commodity c ON c.id = b.commodity_id \
     WHERE b.commodity_id = $1 AND NOT EXISTS \
     (SELECT 1 FROM allocation a WHERE a.bar_id = b.id AND a.state <> 'REVERSED') \
     ORDER BY b.id";

/// M5: the trade's version under `FOR SHARE`, before the first allocation write.
pub(crate) const TRADE_FOR_SHARE: &str =
    "SELECT version::bigint FROM trade WHERE id = $1 FOR SHARE";

/// One `COMMITTED` row with its `package_qty` stamp; `None` back is a live-bar clash.
const INSERT: &str = "INSERT INTO allocation \
     (bar_id, trade_id, state, pinned, delivery_date, package_qty) \
     VALUES ($1, $2, 'COMMITTED', $3, $4::date, $5) \
     ON CONFLICT (bar_id) WHERE state <> 'REVERSED' DO NOTHING RETURNING id";

/// `INSERT` with a NULL stamp: `Param` has no NULL.
const INSERT_NO_PACKAGE: &str = "INSERT INTO allocation \
     (bar_id, trade_id, state, pinned, delivery_date, package_qty) \
     VALUES ($1, $2, 'COMMITTED', $3, $4::date, NULL) \
     ON CONFLICT (bar_id) WHERE state <> 'REVERSED' DO NOTHING RETURNING id";

type CandidateRow = (i64, String, i64, String, i32, i64, String, i32, i64);
type PinRow = (i64, i64, bool, i64, i64, Option<i64>);
type BarRow = (i64, i64, i64, Option<i64>);

/// Postgres `CommitStore` over a pool.
#[derive(Clone)]
pub struct PgCommitStore {
    pool: PgPool,
}

impl PgCommitStore {
    /// Builds the store over `pool`.
    pub fn new(pool: PgPool) -> PgCommitStore {
        PgCommitStore { pool }
    }

    async fn read(&self, run: &AllotRun) -> Result<RunSnapshot, Error> {
        let candidates: Vec<CandidateRow> = sqlx::query_as(CANDIDATES)
            .bind(run.party.get())
            .bind(date_text(run.date))
            .fetch_all(&self.pool)
            .await
            .map_err(map)?;
        let Some(&(.., commodity)) = candidates.first() else {
            let next: Option<String> = sqlx::query_scalar(NOT_DUE_UNTIL)
                .bind(run.party.get())
                .bind(date_text(run.date))
                .fetch_one(&self.pool)
                .await
                .map_err(map)?;
            return Ok(RunSnapshot {
                not_due_until: next.as_deref().map(parse_date).transpose()?,
                ..RunSnapshot::default()
            });
        };
        if candidates.iter().any(|c| c.8 != commodity) {
            return Err(Error::new(
                ErrorCode::Validation,
                "run candidates span more than one commodity",
            ));
        }
        let ids: Vec<i64> = candidates.iter().map(|c| c.0).collect();
        let pins: Vec<PinRow> = sqlx::query_as(PINS)
            .bind(&ids)
            .fetch_all(&self.pool)
            .await
            .map_err(map)?;
        let free: Vec<BarRow> = sqlx::query_as(FREE_BARS)
            .bind(commodity)
            .fetch_all(&self.pool)
            .await
            .map_err(map)?;

        let mut snap = RunSnapshot::default();
        let mut input = SolveInput::default();
        for c in &candidates {
            input.trades.push(SolveTrade::new(
                TradeId::new(c.0),
                side(&c.1)?,
                LegalEntityId::new(c.2),
                parse_date(&c.3)?,
                c.4,
                Qty::from_e4(c.5),
                price_state(&c.6)?,
            ));
            snap.trades.push(TradeVersion {
                trade_id: TradeId::new(c.0),
                version: Version::new(c.7),
            });
        }
        // Pinned bars go to the solver too: M11 keeps a pin only when its bar is in `bars`.
        let mut kept: Vec<BarRow> = Vec::with_capacity(pins.len());
        for p in &pins {
            input
                .pins
                .push(PlanLine::new(BarId::new(p.0), TradeId::new(p.1), p.2));
            kept.push((p.0, p.3, p.4, p.5));
        }
        let (bars, bar_cap) = cap_bars(kept, free, SOLVER_MAX_BARS, |b| b.0);
        for &(id, weight, commodity_id, package) in &bars {
            input
                .bars
                .push(SolveBar::new(BarId::new(id), Qty::from_e4(weight)));
            snap.bars.push(BarMeta {
                bar_id: BarId::new(id),
                commodity_id: CommodityId::new(commodity_id),
                package_qty: Qty::from_e4(package.unwrap_or(0)),
                commodity_package_qty: package.map(Qty::from_e4),
            });
        }
        snap.input = input;
        snap.bar_cap = bar_cap;
        Ok(snap)
    }
}

/// `FOR SHARE` on each distinct trade of `rows` in ascending id; a missing trade or a version other
/// than the row's is `VERSION_STALE`.
async fn lock_trades(tx: &mut Box<dyn Tx>, rows: &[NewAllocation]) -> Result<(), Error> {
    let mut wanted: Vec<(TradeId, Version)> =
        rows.iter().map(|r| (r.trade_id, r.trade_version)).collect();
    wanted.sort_unstable();
    wanted.dedup();
    let mut locked: Option<(TradeId, Option<i64>)> = None;
    for (id, version) in wanted {
        let current = match locked {
            Some((done, current)) if done == id => current,
            _ => {
                let current = tx
                    .fetch_i64(TRADE_FOR_SHARE, &[Param::I64(id.get())])
                    .await?;
                locked = Some((id, current));
                current
            }
        };
        if current != Some(i64::from(version.get())) {
            return Err(Error::new(
                ErrorCode::VersionStale,
                "trade version changed since the snapshot",
            ));
        }
    }
    Ok(())
}

#[async_trait]
impl CommitStore for PgCommitStore {
    async fn snapshot(&self, run: &AllotRun) -> Result<RunSnapshot, Error> {
        self.read(run).await
    }

    async fn save(
        &self,
        tx: &mut Box<dyn Tx>,
        rows: &[NewAllocation],
    ) -> Result<Vec<SavedAllocation>, Error> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        lock_trades(tx, rows).await?;
        let mut ordered: Vec<&NewAllocation> = rows.iter().collect();
        ordered.sort_unstable_by_key(|r| r.bar_id);
        let mut saved = Vec::with_capacity(rows.len());
        for r in ordered {
            let mut params = vec![
                Param::I64(r.bar_id.get()),
                Param::I64(r.trade_id.get()),
                Param::Bool(r.pinned),
                Param::Text(date_text(r.delivery_date).into()),
            ];
            let sql = match r.package_qty {
                Some(q) => {
                    params.push(Param::I64(q.e4()));
                    INSERT
                }
                None => INSERT_NO_PACKAGE,
            };
            let Some(id) = tx.fetch_i64(sql, &params).await? else {
                return Err(Error::new(
                    ErrorCode::BarAllocated,
                    "bar already has a live allocation",
                ));
            };
            saved.push(SavedAllocation {
                alloc_id: AllocationId::new(id),
                bar_id: r.bar_id,
            });
        }
        Ok(saved)
    }
}

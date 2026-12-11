//! `PgAllocService`: the `AllocService` port over the Postgres stores (spec R10, R11). Each
//! method delegates to its unit; only `impact` is new.

use std::sync::Arc;

use async_trait::async_trait;
use sqlx::PgPool;
use toolaah_clock::Sleep;
use toolaah_ports::{
    AliasMatcher, AllocEngine, AllocService, AllotRun, Clock, Db, Error, ErrorCode, ExcessLedger,
    ImpactPreview, Ingest, IstDate, Ledger, Mono, Plan, SolveErr, SolveInput, TradePatch, Units,
    UtcTime, WriteCtx,
};
use toolaah_types::{TradeId, Version};

use super::commit::PgCommitStore;
use super::error::internal;
use super::path_b::PgPathBStore;
use super::reallot::PgReallotStore;
use crate::bar_cap::{CapHit, CapLog, NARROW_BY_LOT, StderrCapLog};
use crate::commit::Committer;
use crate::path_b::PathBService;
use crate::reallot::Reallot;

/// `AllocEngine` over the shared `Arc`, for `Reallot`'s generic engine.
struct Engine(Arc<dyn AllocEngine>);

impl AllocEngine for Engine {
    fn solve(&self, input: &SolveInput) -> Result<Plan, SolveErr> {
        self.0.solve(input)
    }
}

/// `Clock` over the shared `Arc`, for `Reallot`'s generic clock.
struct SharedClock(Arc<dyn Clock>);

impl Clock for SharedClock {
    fn now_utc(&self) -> UtcTime {
        self.0.now_utc()
    }

    fn today_ist(&self) -> IstDate {
        self.0.today_ist()
    }

    fn monotonic(&self) -> Mono {
        self.0.monotonic()
    }

    fn sleep_until(&self, deadline: Mono) -> Sleep {
        self.0.sleep_until(deadline)
    }
}

/// M12 `AllocService` on Postgres (03-hld-modules §2 M12). `engine` is the M11 `Solver` that
/// core-bin also sets as `AllocEngine` (evidence/U2.05/defects.md item 2).
pub struct PgAllocService {
    committer: Committer<PgCommitStore>,
    reallot: Reallot<PgReallotStore, Engine, SharedClock>,
    path_b: PathBService<PgPathBStore>,
    store: PgReallotStore,
    engine: Arc<dyn AllocEngine>,
    units: Arc<dyn Units>,
}

impl PgAllocService {
    /// Builds the service and its stores over `pool`.
    // Spec R10 fixes this argument list: the pool plus every port the three units take.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        pool: PgPool,
        db: Arc<dyn Db>,
        engine: Arc<dyn AllocEngine>,
        excess: Arc<dyn ExcessLedger>,
        ledger: Arc<dyn Ledger>,
        clock: Arc<dyn Clock>,
        ingest: Arc<dyn Ingest>,
        alias: Arc<dyn AliasMatcher>,
        units: Arc<dyn Units>,
    ) -> PgAllocService {
        let store = PgReallotStore::new(pool.clone(), clock.clone());
        PgAllocService {
            committer: Committer::new(
                PgCommitStore::new(pool.clone()),
                db.clone(),
                engine.clone(),
                excess,
                ledger.clone(),
                clock.clone(),
            ),
            reallot: Reallot::new(
                store.clone(),
                Engine(engine.clone()),
                SharedClock(clock.clone()),
            ),
            path_b: PathBService::new(
                ingest,
                alias,
                units.clone(),
                db,
                ledger,
                clock,
                PgPathBStore::new(pool),
            ),
            store,
            engine,
            units,
        }
    }
}

/// Maps an M11 solver failure as `reallot` does, "narrow by lot" included (CR-106).
fn solve_error(e: SolveErr, bar_cap: Option<CapHit>) -> Error {
    match e {
        SolveErr::Infeasible if bar_cap.is_some() => {
            Error::new(ErrorCode::Validation, NARROW_BY_LOT)
        }
        SolveErr::Infeasible => Error::new(
            ErrorCode::Validation,
            "re-allot infeasible: no plan satisfies the pins and quantities",
        ),
        SolveErr::TooMany(n) => Error::new(
            ErrorCode::Validation,
            format!("re-allot has too many bars for the solver: {n}"),
        ),
    }
}

#[async_trait]
impl AllocService for PgAllocService {
    async fn commit(&self, ctx: &WriteCtx, run: AllotRun) -> Result<Plan, Error> {
        self.committer.commit(ctx, run).await
    }

    async fn reallot(&self, trade_id: TradeId, version: Version) -> Result<(), Error> {
        self.reallot.reallot(trade_id, version).await
    }

    async fn path_b(&self, ctx: &WriteCtx, xlsx: Vec<u8>) -> Result<Plan, Error> {
        self.path_b.path_b(ctx, xlsx).await
    }

    /// Reads only: the re-allot snapshot, then M11 with the patch's `qty` (in the commodity's base
    /// unit) and `side` applied to this trade. No txn is opened and no row changes.
    async fn impact(&self, trade_id: TradeId, patch: TradePatch) -> Result<ImpactPreview, Error> {
        let read = self.store.read(trade_id).await?;
        let bar_cap = read.snapshot.bar_cap;
        let mut input = read.snapshot.input;
        let Some(trade) = input.trades.iter_mut().find(|t| t.id == trade_id) else {
            return Err(internal("snapshot has no row for the trade"));
        };
        if let Some(qty) = &patch.qty {
            trade.qty = self.units.convert(qty, &read.base_unit)?;
        }
        if let Some(side) = patch.side {
            trade.side = side;
        }
        if let Some(hit) = bar_cap {
            StderrCapLog.cap_hit(hit);
        }
        let proposed = self
            .engine
            .solve(&input)
            .map_err(|e| solve_error(e, bar_cap))?;
        let mut current = Plan::default();
        current.lines = read.live;
        Ok(ImpactPreview::new(trade_id, current, proposed))
    }
}

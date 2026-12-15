//! `Committer`: the commit flow (spec R4, R5).

use std::fmt::Write as _;
use std::sync::Arc;

use toolaah_ports::{
    AllocEngine, AllotRun, Clock, Db, Error, ErrorCode, ExcessEntryIn, ExcessLedger, FieldErr,
    IstDate, Ledger, NewEvent, Plan, PlanLine, SolveErr, SolveInput, UtcTime, WriteCtx,
};
use toolaah_types::{BarId, CommodityId, LegalEntityId, Qty, Version};

use super::store::{CommitStore, NewAllocation, RunSnapshot, SavedAllocation};
use crate::bar_cap::{CapHit, CapLog, NARROW_BY_LOT, StderrCapLog};

/// Commits one allotment run. Its `commit` has the `AllocService::commit` signature.
pub struct Committer<S: CommitStore> {
    store: S,
    db: Arc<dyn Db>,
    engine: Arc<dyn AllocEngine>,
    excess: Arc<dyn ExcessLedger>,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
    /// Where a capped snapshot's hit is logged (CR-106).
    cap_log: Arc<dyn CapLog>,
}

/// What the excess entry of one new row needs, gathered before BEGIN.
struct RowExcess {
    bar_id: BarId,
    legal_entity_id: LegalEntityId,
    commodity_id: CommodityId,
    weight: Qty,
    package_qty: Qty,
}

impl<S: CommitStore> Committer<S> {
    /// Builds a committer over its store and ports.
    pub fn new(
        store: S,
        db: Arc<dyn Db>,
        engine: Arc<dyn AllocEngine>,
        excess: Arc<dyn ExcessLedger>,
        ledger: Arc<dyn Ledger>,
        clock: Arc<dyn Clock>,
    ) -> Committer<S> {
        Committer {
            store,
            db,
            engine,
            excess,
            ledger,
            clock,
            cap_log: Arc::new(StderrCapLog),
        }
    }

    /// Logs bar cap hits to `log` instead of stderr (CR-106).
    pub fn with_cap_log(self, log: Arc<dyn CapLog>) -> Self {
        Committer {
            cap_log: log,
            ..self
        }
    }

    /// Solves `run` before BEGIN, then saves rows, excess and one ledger event in one txn.
    pub async fn commit(&self, ctx: &WriteCtx, run: AllotRun) -> Result<Plan, Error> {
        if run.peti == 0 {
            return Err(peti_error("peti must be at least 1", "min_1"));
        }
        let snapshot = self.store.snapshot(&run).await?;
        if snapshot.input.trades.is_empty()
            && let Some(due) = snapshot.not_due_until
        {
            return Err(not_due_error(due));
        }
        if let Some(hit) = snapshot.bar_cap {
            self.cap_log.cap_hit(hit);
        }
        let plan = self
            .engine
            .solve(&snapshot.input)
            .map_err(|e| solve_error(e, snapshot.bar_cap))?;
        let (mut rows, row_excess) = plan_rows(&snapshot, &plan, &run)?;
        super::package_qty_stamp_hook::stamp(&mut rows, &snapshot.bars)?;

        // BEGIN only now; any `?` below drops `tx` without COMMIT, which rolls back.
        let mut tx = self.db.tx().await?;
        let mut saved = self.store.save(&mut tx, &rows).await?;
        if saved.len() != rows.len() {
            return Err(internal("store saved a different number of rows"));
        }
        saved.sort_unstable_by_key(|s| s.alloc_id);
        for s in &saved {
            if let Some(entry) = excess_entry(&row_excess, s)? {
                self.excess.post(&mut tx, entry).await?;
            }
        }
        let event = commit_event(ctx, &run, &plan, &saved, self.clock.now_utc());
        self.ledger.append(&mut tx, event).await?;
        tx.commit().await?;
        Ok(plan)
    }
}

/// Checks the plan against the snapshot and builds the new rows sorted by `bar_id` (spec R5.4, R5.5).
fn plan_rows(
    snapshot: &RunSnapshot,
    plan: &Plan,
    run: &AllotRun,
) -> Result<(Vec<NewAllocation>, Vec<RowExcess>), Error> {
    let input = &snapshot.input;
    let mut bars: Vec<BarId> = plan.lines.iter().map(|l| l.bar_id).collect();
    bars.sort_unstable();
    if bars.windows(2).any(|w| matches!(w, [a, b] if a == b)) {
        return Err(internal("plan has a bar on two lines"));
    }
    let new_count = plan.lines.iter().filter(|l| !is_pin(input, l)).count();
    if new_count > usize::try_from(run.peti).unwrap_or(usize::MAX) {
        return Err(internal("plan has more new lines than peti"));
    }

    let mut rows = Vec::with_capacity(new_count);
    let mut row_excess = Vec::with_capacity(new_count);
    for line in &plan.lines {
        let Some(trade) = input.trades.iter().find(|t| t.id == line.trade_id) else {
            return Err(internal("plan line trade is not in the snapshot"));
        };
        let free = input.bars.iter().find(|b| b.id == line.bar_id);
        if free.is_none() && !input.pins.iter().any(|p| p.bar_id == line.bar_id) {
            return Err(internal("plan line bar is not in the snapshot"));
        }
        if is_pin(input, line) {
            continue;
        }
        let Some(bar) = free else {
            return Err(internal("new plan line on a pinned bar"));
        };
        let Some(meta) = snapshot.bars.iter().find(|m| m.bar_id == line.bar_id) else {
            return Err(internal("no bar metadata for a new plan line"));
        };
        let Some(version) = snapshot.trades.iter().find(|v| v.trade_id == line.trade_id) else {
            return Err(internal("no trade version for a new plan line"));
        };
        rows.push(NewAllocation {
            bar_id: line.bar_id,
            trade_id: line.trade_id,
            pinned: line.pinned,
            delivery_date: run.date,
            trade_version: version.version,
            package_qty: None,
        });
        row_excess.push(RowExcess {
            bar_id: line.bar_id,
            legal_entity_id: trade.legal_entity_id,
            commodity_id: meta.commodity_id,
            weight: bar.weight,
            package_qty: meta.package_qty,
        });
    }
    rows.sort_unstable_by_key(|r| r.bar_id);
    row_excess.sort_unstable_by_key(|r| r.bar_id);
    Ok((rows, row_excess))
}

/// A line equal by bar and trade to a live pin; it is kept, not re-inserted.
fn is_pin(input: &SolveInput, line: &PlanLine) -> bool {
    input
        .pins
        .iter()
        .any(|p| p.bar_id == line.bar_id && p.trade_id == line.trade_id)
}

/// Excess per allocation = bar weight - package size (ADR-004); `None` for a zero delta, which is
/// no excess and is not posted (CR-161).
fn excess_entry(
    row_excess: &[RowExcess],
    saved: &SavedAllocation,
) -> Result<Option<ExcessEntryIn>, Error> {
    let Some(r) = row_excess.iter().find(|r| r.bar_id == saved.bar_id) else {
        return Err(internal("store saved a bar it was not given"));
    };
    let Ok(qty_delta) = r.weight.checked_sub(r.package_qty) else {
        return Err(internal("excess qty overflow"));
    };
    if qty_delta.e4() == 0 {
        return Ok(None);
    }
    Ok(Some(ExcessEntryIn::new(
        r.legal_entity_id,
        r.commodity_id,
        qty_delta,
        saved.alloc_id,
    )))
}

/// The one ledger event of a commit; `after` is hand-built JSON (spec R5.9).
fn commit_event(
    ctx: &WriteCtx,
    run: &AllotRun,
    plan: &Plan,
    saved: &[SavedAllocation],
    at: UtcTime,
) -> NewEvent {
    let date = ymd(run.date);
    let mut after = String::with_capacity(64 + 72 * plan.lines.len());
    let _ = write!(
        after,
        r#"{{"date":"{date}","party":{},"peti":{},"lines":["#,
        run.party.get(),
        run.peti
    );
    for (i, line) in plan.lines.iter().enumerate() {
        // Kept pins were not saved, so they find no row and get `null`.
        let alloc_id = match saved.iter().find(|s| s.bar_id == line.bar_id) {
            Some(s) => s.alloc_id.get().to_string(),
            None => "null".to_owned(),
        };
        let _ = write!(
            after,
            r#"{}{{"bar_id":{},"trade_id":{},"alloc_id":{alloc_id},"pinned":{}}}"#,
            if i == 0 { "" } else { "," },
            line.bar_id.get(),
            line.trade_id.get(),
            line.pinned
        );
    }
    after.push_str("]}");

    let mut event = NewEvent::new(
        at,
        ctx.actor.clone(),
        ctx.source,
        "allocation.commit",
        "allotment",
        format!("{}:{date}", run.party.get()),
        Version::INITIAL,
    );
    event.msg_id = ctx.msg_id.clone();
    event.after = Some(after);
    event
}

fn ymd(d: IstDate) -> String {
    format!("{:04}-{:02}-{:02}", d.year, d.month, d.day)
}

/// An infeasible solve after a bar cap hit is "narrow by lot" (CR-106, ADR-031 §4).
fn solve_error(e: SolveErr, bar_cap: Option<CapHit>) -> Error {
    match e {
        SolveErr::Infeasible if bar_cap.is_some() => peti_error(NARROW_BY_LOT, "infeasible"),
        SolveErr::Infeasible => peti_error("no plan fills the run", "infeasible"),
        SolveErr::TooMany(_) => peti_error("more bars than the solver takes", "too_many_bars"),
    }
}

fn peti_error(detail: &'static str, rule: &'static str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, detail);
    e.fields.push(FieldErr::new("peti", rule));
    e
}

/// No due candidate but an open sale due after the run date (CR-161, FR-124).
fn not_due_error(due: IstDate) -> Error {
    let mut e = Error::new(
        ErrorCode::Validation,
        format!("sale is not due until {} (FR-124)", ymd(due)),
    );
    e.fields.push(FieldErr::new("date", "not_due"));
    e
}

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

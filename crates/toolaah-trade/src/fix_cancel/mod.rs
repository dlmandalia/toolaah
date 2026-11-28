#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! U1.15 (M09): fix lines, cancel of open quantity and MCX fix routing (FR-50, FR-48, FR-101).
//!
//! - **Store seam.** Storage goes through [`FixCancelStore`]. Each fix or cancel makes one
//!   read and at most one write call; the store does that write as one transaction together
//!   with its ledger event, so an error writes nothing.
//! - **Two meanings of "open".** For a fix, open is the peti not yet priced
//!   (`qty_packages - fixed_peti`); fixed + open = `qty_packages` on the one row (FR-50). For a
//!   cancel, open is the quantity not yet delivered or cancelled
//!   (`qty - delivered_qty - cancelled_qty`); the delivered part is never cancelled, and the
//!   dependents are handed to the store to unwind newest first (FR-48).
//! - **Routing.** [`route_fix`] sends an MCX fix to the oldest candidate, lowest
//!   `(trade_day, serial)`, when all premiums match, and returns `AMBIGUOUS` with the candidates
//!   when they differ. A fix is never split across trades (FR-101).
//! - **Elsewhere or pending a CR.** Storage of fix lines and part cancels (schema CR via M00),
//!   the port change for a part fix (`TradeService::fix` takes one price), the actual reversal of
//!   dependents (M12, the document modules, W2) and `impl TradeService` (wave integrator).
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes) and the port returns it
// by value, so result_large_err fires on every helper; as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::future::Future;

use toolaah_ports::{Error, ErrorCode, FieldErr, FixLine, IstDate, PricingType, Trade, WriteCtx};
use toolaah_types::{Money, Qty, TradeId, Version};

/// A record that depends on the not-yet-delivered part of a trade (FR-48).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependent {
    /// Opaque kind, e.g. an allocation or a document; the store interprets it.
    pub kind: String,
    /// Id of the dependent row.
    pub id: i64,
    /// Creation order; higher is newer.
    pub created_seq: i64,
}

/// What a fix or cancel needs to know about one trade.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixCancelView {
    /// The trade as the port returns it.
    pub trade: Trade,
    /// `trade.void`.
    pub void: bool,
    /// `price_state = OPEN_PRICED`.
    pub priced: bool,
    /// `trade.qty_packages`; `None` when the commodity is not counted in peti.
    pub qty_packages: Option<u32>,
    /// Sum of the peti in existing fix lines.
    pub fixed_peti: u32,
    /// Delivered quantity, in the unit of `trade.qty`.
    pub delivered_qty: Qty,
    /// Already-cancelled quantity, in the unit of `trade.qty`.
    pub cancelled_qty: Qty,
    /// Dependents of the not-yet-delivered part.
    pub dependents: Vec<Dependent>,
}

/// One fix line to append under the trade (FR-50). `peti: None` means the whole trade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixLineRec {
    /// Peti fixed by this line.
    pub peti: Option<u32>,
    /// MCX price of this line.
    pub mcx_paise: Money,
}

/// The cancel the store carries out (FR-48).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CancelPlan {
    /// Quantity to cancel: the open part only.
    pub cancel_qty: Qty,
    /// Void the trade: true only when nothing was delivered or cancelled before.
    pub void: bool,
    /// Dependents to unwind, in this order (newest first).
    pub unwind: Vec<Dependent>,
}

/// Result of a store write.
#[allow(clippy::large_enum_variant)] // `Trade` by value, as the port returns it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteOutcome {
    /// Written; the trade at the next version.
    Written(Trade),
    /// `expected` no longer matches the stored version; nothing written.
    Stale,
}

/// Storage seam for fixes and cancels. The integrator implements it on Postgres.
///
/// Every write is all-or-nothing: one transaction that includes its single ledger event. A
/// write never deletes rows and keeps document numbers.
pub trait FixCancelStore: Send + Sync {
    /// The trade and its fix/cancel state; `None` when the id is unknown.
    fn read(
        &self,
        id: TradeId,
    ) -> impl Future<Output = Result<Option<FixCancelView>, Error>> + Send;

    /// Appends `lines` under the same trade (never a new trade row), sets `OPEN_PRICED` when
    /// `fully_priced` and bumps the version, if the stored version is `expected`.
    fn write_fix(
        &self,
        id: TradeId,
        expected: Version,
        lines: Vec<FixLineRec>,
        fully_priced: bool,
    ) -> impl Future<Output = Result<WriteOutcome, Error>> + Send;

    /// Runs the `plan.unwind` steps in order, marks the cancel and appends one ledger event, if
    /// the stored version is `expected`. A failed step writes nothing and returns its error.
    fn write_cancel(
        &self,
        id: TradeId,
        expected: Version,
        plan: CancelPlan,
    ) -> impl Future<Output = Result<WriteOutcome, Error>> + Send;
}

/// Fix and cancel rules over a [`FixCancelStore`]. Method signatures match `TradeService`.
pub struct FixCancel<S: FixCancelStore> {
    store: S,
}

impl<S: FixCancelStore> FixCancel<S> {
    /// Wraps a store.
    pub fn new(store: S) -> FixCancel<S> {
        FixCancel { store }
    }

    /// Whole fix of every open peti at `mcx_paise` (`TradeService::fix`; FR-50).
    pub async fn fix(
        &self,
        _ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
        mcx_paise: Money,
    ) -> Result<Trade, Error> {
        if mcx_paise.paise() <= 0 {
            return Err(validation("mcx_paise", "positive"));
        }
        let view = self.load_fixable(id, expected).await?;
        if view.priced {
            return Err(validation("id", "already_priced"));
        }
        let peti = match view.qty_packages {
            Some(total) => {
                let open = open_peti(total, view.fixed_peti)?;
                if open == 0 {
                    return Err(validation("id", "nothing_open"));
                }
                Some(open)
            }
            None if view.fixed_peti == 0 => None,
            None => return Err(validation("id", "nothing_open")),
        };
        let lines = vec![FixLineRec { peti, mcx_paise }];
        written(self.store.write_fix(id, expected, lines, true).await?)
    }

    /// Part fix: all `lines` under the one trade, applied together or not at all (FR-50).
    pub async fn fix_lines(
        &self,
        _ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
        lines: &[FixLine],
    ) -> Result<Trade, Error> {
        let (recs, sum) = check_lines(lines)?;
        let view = self.load_fixable(id, expected).await?;
        let Some(total) = view.qty_packages else {
            return Err(validation("lines", "no_packages"));
        };
        let open = open_peti(total, view.fixed_peti)?;
        if sum > open {
            return Err(validation("lines", "exceeds_open"));
        }
        let fully_priced = sum == open;
        written(
            self.store
                .write_fix(id, expected, recs, fully_priced)
                .await?,
        )
    }

    /// Cancels the open quantity and unwinds its dependents newest first
    /// (`TradeService::cancel`; FR-48).
    pub async fn cancel(
        &self,
        _ctx: &WriteCtx,
        id: TradeId,
        expected: Version,
    ) -> Result<Trade, Error> {
        let view = self.load(id, expected).await?;
        if view.void {
            return Err(validation("id", "void"));
        }
        let open = view
            .trade
            .qty
            .value
            .checked_sub(view.delivered_qty)
            .and_then(|q| q.checked_sub(view.cancelled_qty))
            .map_err(|_| validation("id", "overflow"))?;
        if open.e4() <= 0 {
            return Err(validation("id", "nothing_open"));
        }
        let mut unwind = view.dependents;
        unwind.sort_by(|a, b| {
            b.created_seq
                .cmp(&a.created_seq)
                .then_with(|| b.id.cmp(&a.id))
        });
        let plan = CancelPlan {
            cancel_qty: open,
            void: view.delivered_qty.e4() == 0 && view.cancelled_qty.e4() == 0,
            unwind,
        };
        written(self.store.write_cancel(id, expected, plan).await?)
    }

    /// Reads the trade and checks existence, version and that a next version exists.
    async fn load(&self, id: TradeId, expected: Version) -> Result<FixCancelView, Error> {
        let view = self
            .store
            .read(id)
            .await?
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "trade not found"))?;
        if view.trade.version != expected {
            return Err(Error::new(ErrorCode::VersionStale, "trade version changed"));
        }
        if expected.next().is_err() {
            return Err(Error::new(ErrorCode::Internal, "trade version overflow"));
        }
        Ok(view)
    }

    /// [`Self::load`] plus the fixable-trade rules: not void, `UnfixedMcxLater`.
    async fn load_fixable(&self, id: TradeId, expected: Version) -> Result<FixCancelView, Error> {
        let view = self.load(id, expected).await?;
        if view.void {
            return Err(validation("id", "void"));
        }
        if view.trade.pricing_type != PricingType::UnfixedMcxLater {
            return Err(validation("id", "not_unfixed_mcx_later"));
        }
        Ok(view)
    }
}

/// A trade an MCX fix may go to (FR-101).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FixCandidate {
    /// Trade id.
    pub id: TradeId,
    /// Trade day.
    pub trade_day: IstDate,
    /// Serial within the trade day.
    pub serial: i32,
    /// Premium; candidates are compared on this.
    pub premium_paise: Option<Money>,
    /// Peti not yet fixed.
    pub open_peti: u32,
}

/// Picks the trade an MCX fix goes to (FR-101). `peti: None` is a whole fix. Pure, no I/O.
///
/// Equal premiums (including all `None`) pick the oldest, lowest `(trade_day, serial)`.
/// Different premiums return `AMBIGUOUS` with one field per candidate, oldest first: path
/// `candidates[<index in the input>]`, rule the trade id. The caller opens the ask.
pub fn route_fix(candidates: &[FixCandidate], peti: Option<u32>) -> Result<TradeId, Error> {
    let mut order: Vec<(usize, &FixCandidate)> = candidates.iter().enumerate().collect();
    order.sort_by_key(|(_, c)| (c.trade_day, c.serial, c.id.get()));
    let Some(&(_, oldest)) = order.first() else {
        return Err(Error::new(ErrorCode::NotFound, "no open trade to fix"));
    };
    if order
        .iter()
        .any(|(_, c)| c.premium_paise != oldest.premium_paise)
    {
        let mut err = Error::new(ErrorCode::Ambiguous, "premiums differ; ask which trade");
        err.fields = order
            .iter()
            .map(|(i, c)| FieldErr::new(format!("candidates[{i}]"), c.id.get().to_string()))
            .collect();
        return Err(err);
    }
    if let Some(n) = peti
        && n > oldest.open_peti
    {
        return Err(validation("peti", "exceeds_open"));
    }
    Ok(oldest.id)
}

/// Checks the shape of part-fix lines; returns the records and the peti sum.
fn check_lines(lines: &[FixLine]) -> Result<(Vec<FixLineRec>, u32), Error> {
    if lines.is_empty() {
        return Err(validation("lines", "required"));
    }
    let mut fields = Vec::new();
    let mut recs = Vec::with_capacity(lines.len());
    for (i, l) in lines.iter().enumerate() {
        let peti = l.peti.filter(|p| *p > 0);
        if peti.is_none() {
            fields.push(FieldErr::new(format!("lines[{i}].peti"), "positive"));
        }
        let mcx = l.mcx.filter(|m| m.paise() > 0);
        if mcx.is_none() {
            fields.push(FieldErr::new(format!("lines[{i}].mcx"), "positive"));
        }
        if let (Some(peti), Some(mcx_paise)) = (peti, mcx) {
            recs.push(FixLineRec {
                peti: Some(peti),
                mcx_paise,
            });
        }
    }
    if !fields.is_empty() {
        let mut err = Error::new(ErrorCode::Validation, "invalid fix lines");
        err.fields = fields.into_iter().collect();
        return Err(err);
    }
    let sum = recs
        .iter()
        .try_fold(0u32, |acc, r| acc.checked_add(r.peti.unwrap_or(0)))
        .ok_or_else(|| validation("lines", "overflow"))?;
    Ok((recs, sum))
}

/// Peti not yet fixed, `qty_packages - fixed_peti`.
fn open_peti(total: u32, fixed: u32) -> Result<u32, Error> {
    total
        .checked_sub(fixed)
        .ok_or_else(|| validation("id", "overflow"))
}

/// Maps a store write to the port result.
fn written(out: WriteOutcome) -> Result<Trade, Error> {
    match out {
        WriteOutcome::Written(t) => Ok(t),
        WriteOutcome::Stale => Err(Error::new(ErrorCode::VersionStale, "trade version changed")),
    }
}

/// A `VALIDATION` error with one field.
fn validation(path: &'static str, rule: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, "fix/cancel rule failed");
    err.fields.push(FieldErr::new(path, rule));
    err
}

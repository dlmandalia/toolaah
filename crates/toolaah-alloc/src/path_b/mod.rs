//! M12 Path B: check a hand-made allotment xlsx bar by bar and save every bar pinned (FR-112..114).
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes); same allowance as toolaah-ports.
#![allow(clippy::result_large_err)]

use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;

use toolaah_ports::{
    AliasMatcher, AllotExtract, AllotLine, Clock, Db, Error, ErrorCode, FieldErr, Ingest,
    IngestErr, IstDate, Ledger, NewEvent, Plan, PlanLine, Tx, Units, WriteCtx,
};
use toolaah_types::{AllocationId, BarId, CommodityId, PartyId, Qty, TradeId, Version};

/// Largest accepted file (errors.toml 1004 `PAYLOAD_TOO_LARGE`).
const MAX_FILE_BYTES: usize = 10_485_760;
/// Most lines per sheet: the M11 bar cap (04-lld/01-budgets-pure M11).
const MAX_LINES: usize = 100;
/// Most bytes of a party or bar number; longer values are not echoed back.
const MAX_TEXT_BYTES: usize = 64;

/// A received bar with a given `bar_no` (sql/0003 `bar`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StockBar {
    /// `bar.id`.
    pub id: BarId,
    /// `bar.commodity_id`.
    pub commodity_id: CommodityId,
    /// `bar.weight` at 1e-4 of the base unit.
    pub weight: Qty,
    /// The bar's live allocation, if any (`allocation_bar_live_uq`).
    pub live: Option<LiveAlloc>,
}

/// A live allocation of a bar and who holds it (sql/0003 `allocation`, `trade.counterparty_id`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LiveAlloc {
    /// `allocation.trade_id`.
    pub trade_id: TradeId,
    /// Counterparty name of that trade.
    pub holder: String,
}

/// An open, non-void sell trade (sql/0003 `trade`, `trade_delivery_v.allocated_peti`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenTrade {
    /// `trade.id`.
    pub id: TradeId,
    /// `trade.trade_day`.
    pub trade_day: IstDate,
    /// `trade.serial`.
    pub serial: i32,
    /// `trade.qty_packages`.
    pub qty_packages: Option<u32>,
    /// Live allocations of the trade, one per peti.
    pub allocated_peti: u32,
}

/// Reads and writes Path B needs beyond the shared ports.
pub trait PathBStore: Send + Sync {
    /// Every received bar with exactly this `bar_no`.
    fn bars_by_no(&self, bar_no: &str)
    -> impl Future<Output = Result<Vec<StockBar>, Error>> + Send;
    /// Non-void sell trades of `party` for `commodity`.
    fn open_sell_trades(
        &self,
        party: PartyId,
        commodity: CommodityId,
    ) -> impl Future<Output = Result<Vec<OpenTrade>, Error>> + Send;
    /// Inserts one `COMMITTED`, pinned allocation per line in bar-id order inside `tx`; ids come back
    /// in `lines` order. `BAR_ALLOCATED` when a bar already has a live allocation.
    fn save_pinned(
        &self,
        tx: &mut Box<dyn Tx>,
        lines: &[PlanLine],
        delivery_date: IstDate,
    ) -> impl Future<Output = Result<Vec<AllocationId>, Error>> + Send;
}

/// Path B of `AllocService` (03-hld-modules §2 M12; paths/alloc.yaml `POST /allotments/manual`).
pub struct PathBService<S: PathBStore> {
    ingest: Arc<dyn Ingest>,
    alias: Arc<dyn AliasMatcher>,
    units: Arc<dyn Units>,
    db: Arc<dyn Db>,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
    store: S,
}

impl<S: PathBStore> PathBService<S> {
    /// Builds the service from its ports and store.
    pub fn new(
        ingest: Arc<dyn Ingest>,
        alias: Arc<dyn AliasMatcher>,
        units: Arc<dyn Units>,
        db: Arc<dyn Db>,
        ledger: Arc<dyn Ledger>,
        clock: Arc<dyn Clock>,
        store: S,
    ) -> PathBService<S> {
        PathBService {
            ingest,
            alias,
            units,
            db,
            ledger,
            clock,
            store,
        }
    }

    /// `AllocService::path_b`: checks every bar (FR-112), saves nothing if any fails (FR-113), else
    /// saves all bars pinned with one audit event each (FR-114).
    pub async fn path_b(&self, ctx: &WriteCtx, xlsx: Vec<u8>) -> Result<Plan, Error> {
        if xlsx.len() > MAX_FILE_BYTES {
            return Err(Error::new(ErrorCode::PayloadTooLarge, "file is over 10 MB"));
        }
        let extract = self.ingest.allot_extract(&xlsx).map_err(ingest_error)?;
        file_checks(&extract)?;
        let lines = &extract.allocations;
        let mut errs: Vec<(usize, FieldErr)> = Vec::with_capacity(lines.len());
        let mut states: Vec<LineState> = Vec::with_capacity(lines.len());
        let mut seen: HashSet<&str> = HashSet::with_capacity(lines.len());
        for (i, l) in lines.iter().enumerate() {
            states.push(self.check_line(i, l, &mut seen, &mut errs).await?);
        }
        self.assign_trades(lines, &mut states, &mut errs).await?;
        if !errs.is_empty() {
            // Stable sort: line order, rule order within a line (FR-113).
            errs.sort_by_key(|(i, _)| *i);
            let mut e = Error::new(
                ErrorCode::Validation,
                "allotment sheet has errors; nothing saved",
            );
            e.fields.extend(errs.into_iter().map(|(_, f)| f));
            return Err(e);
        }
        let mut plan = Vec::with_capacity(states.len());
        plan.extend(states.iter().filter_map(|s| s.plan));
        self.save(ctx, plan).await
    }

    /// Rules 6a-6f for one line; 6g needs the whole group and runs in `assign_trades`.
    async fn check_line<'a>(
        &self,
        i: usize,
        l: &'a AllotLine,
        seen: &mut HashSet<&'a str>,
        errs: &mut Vec<(usize, FieldErr)>,
    ) -> Result<LineState, Error> {
        let mut st = LineState::default();
        let bar_text = text_ok(&l.bar_no);
        let label = match bar_text {
            Ok(()) => format!("bar {}", l.bar_no),
            Err(_) => format!("line {}", i.saturating_add(1)),
        };
        match bar_text {
            Err(why) => errs.push(field(i, "bar_no", format!("{label}: bar number {why}"))),
            Ok(()) if !seen.insert(l.bar_no.as_str()) => {
                errs.push(field(i, "bar_no", format!("{label}: listed twice")));
            }
            Ok(()) => st.bar = self.check_bar(i, l, &label, errs).await?,
        }
        match text_ok(&l.party) {
            Err(why) => errs.push(field(i, "party", format!("{label}: party {why}"))),
            Ok(()) => st.party = self.check_party(i, l, &label, errs)?,
        }
        Ok(st)
    }

    /// Rules 6c-6e: in stock once, not allotted, within tolerance.
    async fn check_bar(
        &self,
        i: usize,
        l: &AllotLine,
        label: &str,
        errs: &mut Vec<(usize, FieldErr)>,
    ) -> Result<Option<(BarId, CommodityId)>, Error> {
        let bars = self.store.bars_by_no(&l.bar_no).await?;
        let [bar] = bars.as_slice() else {
            let rule = match bars.len() {
                0 => format!("{label}: not in stock"),
                n => format!("{label}: bar number matches {n} bars"),
            };
            errs.push(field(i, "bar_no", rule));
            return Ok(None);
        };
        if let Some(live) = &bar.live {
            let rule = format!("{label}: already given to {}", live.holder);
            errs.push(field(i, "bar_no", rule));
        }
        let tol = self.units.commodity(bar.commodity_id)?.weight_tolerance;
        if !within(l.weight, bar.weight, tol) {
            let rule = format!("{label}: weight is outside the commodity tolerance");
            errs.push(field(i, "weight", rule));
        }
        Ok(Some((bar.id, bar.commodity_id)))
    }

    /// Rule 6f: the party resolves to exactly one party.
    fn check_party(
        &self,
        i: usize,
        l: &AllotLine,
        label: &str,
        errs: &mut Vec<(usize, FieldErr)>,
    ) -> Result<Option<PartyId>, Error> {
        match self.alias.match_alias(&l.party) {
            Ok(found) => {
                if found.is_none() {
                    let rule = format!("{label}: unknown party {}", l.party);
                    errs.push(field(i, "party", rule));
                }
                Ok(found)
            }
            Err(e) if e.code == ErrorCode::Ambiguous => {
                let rule = format!("{label}: party {} matches more than one", l.party);
                errs.push(field(i, "party", rule));
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// Rule 6g: each (party, commodity) group takes free peti of its open sell trades in FIFO
    /// `(trade_day, serial)` order, lines in sheet order.
    async fn assign_trades(
        &self,
        lines: &[AllotLine],
        states: &mut [LineState],
        errs: &mut Vec<(usize, FieldErr)>,
    ) -> Result<(), Error> {
        let mut keys: Vec<(PartyId, CommodityId)> = Vec::with_capacity(states.len());
        for k in states.iter().filter_map(LineState::key) {
            if !keys.contains(&k) {
                keys.push(k);
            }
        }
        for (party, commodity) in keys {
            let mut trades = self.store.open_sell_trades(party, commodity).await?;
            trades.sort_by_key(|t| (t.trade_day, t.serial));
            let mut free: Vec<(TradeId, u32)> = Vec::with_capacity(trades.len());
            free.extend(trades.iter().map(|t| {
                let qty = t.qty_packages.unwrap_or(0);
                (t.id, qty.saturating_sub(t.allocated_peti))
            }));
            let group = states
                .iter_mut()
                .zip(lines)
                .enumerate()
                .filter(|(_, (s, _))| s.key() == Some((party, commodity)));
            for (i, (s, l)) in group {
                let label = format!("bar {}", l.bar_no);
                if free.is_empty() {
                    let rule = format!("{label}: no open trade for {}", l.party);
                    errs.push(field(i, "party", rule));
                    continue;
                }
                match free.iter_mut().find(|(_, n)| *n > 0) {
                    Some((trade, n)) => {
                        *n = n.saturating_sub(1);
                        s.plan = s.bar.map(|(bar, _)| PlanLine::new(bar, *trade, true));
                    }
                    None => {
                        let rule = format!("{label}: peti count exceeded for {}", l.party);
                        errs.push(field(i, "party", rule));
                    }
                }
            }
        }
        Ok(())
    }

    /// FR-114: one transaction, pinned rows first, then one event per allocation, then commit.
    async fn save(&self, ctx: &WriteCtx, lines: Vec<PlanLine>) -> Result<Plan, Error> {
        let mut tx = self.db.tx().await?;
        let today = self.clock.today_ist();
        let ids = self.store.save_pinned(&mut tx, &lines, today).await?;
        let at = self.clock.now_utc();
        for (line, id) in lines.iter().zip(ids) {
            let mut ev = NewEvent::new(
                at,
                ctx.actor.clone(),
                ctx.source,
                "allocation.pin.path_b",
                "allocation",
                id.get().to_string(),
                Version::INITIAL,
            );
            ev.msg_id = ctx.msg_id.clone();
            // Integers only: no sheet text reaches the ledger.
            ev.after = Some(format!(
                "{{\"bar_id\":{},\"trade_id\":{},\"pinned\":true}}",
                line.bar_id.get(),
                line.trade_id.get()
            ));
            self.ledger.append(&mut tx, ev).await?;
        }
        tx.commit().await?;
        let mut plan = Plan::default();
        plan.lines = lines;
        Ok(plan)
    }
}

/// What the checks found for one sheet line.
#[derive(Default)]
struct LineState {
    /// The single stock bar and its commodity.
    bar: Option<(BarId, CommodityId)>,
    /// The resolved party.
    party: Option<PartyId>,
    /// The pinned line, once a trade has a free peti for it.
    plan: Option<PlanLine>,
}

impl LineState {
    /// The (party, commodity) group, when both resolved.
    fn key(&self) -> Option<(PartyId, CommodityId)> {
        self.party.zip(self.bar.map(|(_, c)| c))
    }
}

/// Rule 6a: not blank and at most `MAX_TEXT_BYTES`.
fn text_ok(s: &str) -> Result<(), &'static str> {
    if s.trim().is_empty() {
        Err("is blank")
    } else if s.len() > MAX_TEXT_BYTES {
        Err("is longer than 64 bytes")
    } else {
        Ok(())
    }
}

/// Rule 6e: `|sheet - stock| <= tolerance`; overflow fails.
fn within(sheet: Qty, stock: Qty, tol: Qty) -> bool {
    sheet
        .e4()
        .checked_sub(stock.e4())
        .and_then(i64::checked_abs)
        .is_some_and(|d| d <= tol.e4())
}

fn field(i: usize, name: &str, rule: String) -> (usize, FieldErr) {
    (i, FieldErr::new(format!("allocations[{i}].{name}"), rule))
}

fn validation(path: &'static str, rule: &'static str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, rule);
    e.fields.push(FieldErr::new(path, rule));
    e
}

/// Requirement 4: M28 reader errors to service codes.
fn ingest_error(e: IngestErr) -> Error {
    match e {
        IngestErr::Layout => validation("file", "layout is not a known allotment sheet"),
        IngestErr::Corrupt => validation("file", "file cannot be read"),
        IngestErr::TooLarge => Error::new(ErrorCode::PayloadTooLarge, "file is over 10 MB"),
        IngestErr::Timeout => Error::new(ErrorCode::Deadline, "reading the file took too long"),
    }
}

/// Requirement 5: file-level checks before any per-bar lookup.
fn file_checks(x: &AllotExtract) -> Result<(), Error> {
    if x.allocations.is_empty() {
        return Err(validation("allocations", "the sheet has no lines"));
    }
    if x.allocations.len() > MAX_LINES {
        return Err(validation(
            "allocations",
            "the sheet has more than 100 lines",
        ));
    }
    if !x.unsure_fields.is_empty() {
        let mut e = Error::new(
            ErrorCode::Validation,
            "the code reader is unsure of some fields",
        );
        e.fields.extend((0..x.unsure_fields.len()).map(|i| {
            FieldErr::new(
                format!("unsure_fields[{i}]"),
                "the code reader is unsure of this field",
            )
        }));
        return Err(e);
    }
    Ok(())
}

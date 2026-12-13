//! U1.43 M19 nightly invariants (FR-81; 03-hld-modules §2 M19).
//!
//! [`Nightly::nightly`] has the `Recon::nightly` signature and runs three checks, always all of
//! them, always in this order, collecting one `ReconKind::Mismatch` flag per failing item:
//!
//! 1. **Bars/lots.** A lot fails when its bar count or total bar weight differs from what its
//!    receipt recorded, or its `bar.seq` values do not run 1..n with no gap (no bars: no seq).
//! 2. **Excess.** A (legal entity, commodity) pair fails when the `excess_entry` ledger balance
//!    differs from the excess worked out from live allocations. Live means every allocation state
//!    except `REVERSED` and `PREVIEW`.
//! 3. **Sheet mirror.** `Sheet::shadow_diff()` reports a non-zero diff count.
//!
//! Clean data gives an empty list. A read error stops the run and is returned unchanged, with no
//! partial list. A store that breaks its key order gives `INTERNAL`.
//!
//! DB figures come through [`NightlyStore`] in keyset pages of [`PAGE`] rows, so memory holds one
//! page plus the flags (M19 budget, 04-lld/01-budgets-core: streaming rows, no full load).
//!
//! The unit only reads: it calls no write method of any port and stores nothing. `pg::PgNightlyStore`
//! implements [`NightlyStore`] (CR-130, feature `postgres`) and `service::ReconService` is the
//! joint `impl Recon`. The 21:00 IST trigger (core-bin `scheduler`) and flag delivery live
//! elsewhere.
//!
//! Open gaps (evidence/CR-130/defects.md): the frozen schema has no column for a receipt's recorded
//! bar count or total weight, so `PgNightlyStore` sets [`LotFigures::recorded_count`] /
//! [`LotFigures::recorded_weight`] to the DB bar figures and only the seq rule can fail. `receipt`
//! has no `lot` column either, so a lot with a receipt but no bars is not listed.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing, clippy::float_arithmetic)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::sync::Arc;

use async_trait::async_trait;
use toolaah_ports::{Error, ErrorCode, ReconFlag, ReconKind, Sheet};
use toolaah_types::{CommodityId, LegalEntityId, Qty};

/// Rows asked for per store call (keyset page size).
pub const PAGE: u32 = 1000;

/// One lot's recorded and DB figures (FR-81 bars/lots).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LotFigures {
    /// `bar.lot`.
    pub lot: String,
    /// Bar count the lot's receipt recorded.
    pub recorded_count: u32,
    /// Total weight the lot's receipt recorded.
    pub recorded_weight: Qty,
    /// Count of the lot's `bar` rows.
    pub bar_count: u32,
    /// Sum of the lot's `bar.weight`.
    pub bar_weight: Qty,
    /// Smallest `bar.seq` of the lot; `None` with no bars.
    pub min_seq: Option<i32>,
    /// Largest `bar.seq` of the lot; `None` with no bars.
    pub max_seq: Option<i32>,
}

/// One (legal entity, commodity) pair's excess figures (FR-81 excess = allocations).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExcessFigures {
    /// `excess_entry.legal_entity_id`.
    pub legal_entity_id: LegalEntityId,
    /// `excess_entry.commodity_id`.
    pub commodity_id: CommodityId,
    /// Sum of `excess_entry.qty_delta`, reversals included.
    pub ledger_balance: Qty,
    /// Excess worked out from live allocations.
    pub from_allocations: Qty,
}

/// Keyset cursor of the excess check: orders by legal entity, then commodity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ExcessKey {
    /// Legal entity, the first sort key.
    pub legal_entity_id: LegalEntityId,
    /// Commodity, the second sort key.
    pub commodity_id: CommodityId,
}

/// Read seam for the DB figures of the nightly check.
///
/// Each method returns at most `limit` rows with keys strictly greater than `after` (all rows
/// when `after` is `None`), in ascending key order; a page shorter than `limit` is the last one.
///
/// The implementation reads only (no transaction writes), orders `lot` byte-wise
/// (`COLLATE "C"`), includes a lot that has a receipt record but no bars, and counts every
/// allocation state except `REVERSED` and `PREVIEW` as live.
///
/// Gap: `pg::PgNightlyStore` cannot list a lot that has a receipt record but no bars, because
/// `receipt` (contracts/sql/0003) has no `lot` column; its lots come only from `bar`
/// (evidence/CR-130/defects.md).
#[async_trait]
pub trait NightlyStore: Send + Sync {
    /// Lots after `after`, by `lot`.
    async fn lots_after(&self, after: Option<&str>, limit: u32) -> Result<Vec<LotFigures>, Error>;
    /// Excess pairs after `after`, by [`ExcessKey`].
    async fn excess_after(
        &self,
        after: Option<ExcessKey>,
        limit: u32,
    ) -> Result<Vec<ExcessFigures>, Error>;
}

/// The FR-81 nightly check over a [`NightlyStore`] and the M27 [`Sheet`] port.
pub struct Nightly<S: NightlyStore> {
    store: S,
    sheet: Arc<dyn Sheet>,
}

impl<S: NightlyStore> Nightly<S> {
    /// Builds the check.
    pub fn new(store: S, sheet: Arc<dyn Sheet>) -> Nightly<S> {
        Nightly { store, sheet }
    }

    /// Runs bars/lots, excess and Sheet mirror, in that order (FR-81).
    pub async fn nightly(&self) -> Result<Vec<ReconFlag>, Error> {
        let mut flags = Vec::new();
        self.check_lots(&mut flags).await?;
        self.check_excess(&mut flags).await?;
        let diff = self.sheet.shadow_diff().await?;
        if diff > 0 {
            flags.push(mismatch(format!("sheet_mirror: {diff} rows differ")));
        }
        Ok(flags)
    }

    async fn check_lots(&self, flags: &mut Vec<ReconFlag>) -> Result<(), Error> {
        let mut after: Option<String> = None;
        loop {
            let page = self.store.lots_after(after.as_deref(), PAGE).await?;
            let last_page = is_last(page.len());
            for row in page {
                if after
                    .as_deref()
                    .is_some_and(|prev| row.lot.as_str() <= prev)
                {
                    return Err(out_of_order("lots_after"));
                }
                if lot_fails(&row) {
                    flags.push(lot_flag(&row));
                }
                after = Some(row.lot);
            }
            if last_page {
                return Ok(());
            }
        }
    }

    async fn check_excess(&self, flags: &mut Vec<ReconFlag>) -> Result<(), Error> {
        let mut after: Option<ExcessKey> = None;
        loop {
            let page = self.store.excess_after(after, PAGE).await?;
            let last_page = is_last(page.len());
            for row in page {
                let key = ExcessKey {
                    legal_entity_id: row.legal_entity_id,
                    commodity_id: row.commodity_id,
                };
                if after.is_some_and(|prev| key <= prev) {
                    return Err(out_of_order("excess_after"));
                }
                if row.ledger_balance != row.from_allocations {
                    flags.push(mismatch(format!(
                        "excess legal_entity={} commodity={}: ledger={} allocations={}",
                        row.legal_entity_id.get(),
                        row.commodity_id.get(),
                        row.ledger_balance.e4(),
                        row.from_allocations.e4()
                    )));
                }
                after = Some(key);
            }
            if last_page {
                return Ok(());
            }
        }
    }
}

/// A page shorter than [`PAGE`] is the last one.
fn is_last(rows: usize) -> bool {
    u32::try_from(rows).is_ok_and(|n| n < PAGE)
}

/// The R7 bars/lots rule: count, weight and a gap-free seq 1..n must all hold.
fn lot_fails(l: &LotFigures) -> bool {
    l.bar_count != l.recorded_count || l.bar_weight != l.recorded_weight || !seq_ok(l)
}

fn seq_ok(l: &LotFigures) -> bool {
    if l.bar_count == 0 {
        return l.min_seq.is_none() && l.max_seq.is_none();
    }
    l.min_seq == Some(1)
        && l.max_seq
            .is_some_and(|n| i64::from(n) == i64::from(l.bar_count))
}

fn lot_flag(l: &LotFigures) -> ReconFlag {
    mismatch(format!(
        "bars_lots lot={}: recorded count={} weight={}; db count={} weight={} seq={}..{}",
        l.lot,
        l.recorded_count,
        l.recorded_weight.e4(),
        l.bar_count,
        l.bar_weight.e4(),
        seq_text(l.min_seq),
        seq_text(l.max_seq)
    ))
}

fn seq_text(seq: Option<i32>) -> String {
    seq.map_or_else(|| "-".to_owned(), |n| n.to_string())
}

fn mismatch(detail: String) -> ReconFlag {
    ReconFlag::new(ReconKind::Mismatch, detail)
}

fn out_of_order(method: &str) -> Error {
    Error::new(
        ErrorCode::Internal,
        format!("nightly: {method} returned a key not after the previous key"),
    )
}

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The `Error` shape is fixed by 04-lld/00-error-codes §1 (>= 256 bytes), so result_large_err
// fires on every fn returning it, as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
//! U1.19 M10 duplicate bar flag and mark distinct (02-prd FR-102; 03-hld-modules §2 M10).
//!
//! Key: two different bars match when `supplier_party_id` and `brand_norm` are equal and both
//! `bar_no` are present and byte-for-byte equal (sql/0007_bar_brand.sql). `bar_no` is never
//! trimmed or zero-stripped, so `"007"` does not match `"7"`; `brand` (display) and
//! `commodity_id` play no part. A bar is flagged while it has a match and `distinct_of` is null.
//!
//! Distinct only: `StockService::dup_bar` marks bar `id` distinct and stores the lowest matched
//! id in `bar.distinct_of`. Recording "same" is deferred: the port has no decision field and the
//! schema no column, so it waits for a change request.

use std::future::Future;
use std::sync::Arc;

use toolaah_ports::{
    BarIn, Clock, Db, Error, ErrorCode, FieldErr, Ledger, NewEvent, Tx, UtcTime, WriteCtx,
};
use toolaah_types::{BarId, CommodityId, PartyId, Version};

/// The `bar` columns FR-102 reads (sql/0003 `bar`; sql/0007_bar_brand.sql).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DupBarRow {
    /// `bar.id`.
    pub id: BarId,
    /// `bar.commodity_id`; never part of the key.
    pub commodity_id: CommodityId,
    /// `bar.supplier_party_id` (sql/0007).
    pub supplier_party_id: PartyId,
    /// `bar.brand`, the refiner or mint as entered; display only (sql/0007).
    pub brand: String,
    /// `bar.brand_norm`, generated `lower(btrim(brand))`; read from the column, never computed here (sql/0007).
    pub brand_norm: String,
    /// `bar.bar_no`, raw text with leading zeros kept (sql/0003).
    pub bar_no: Option<String>,
    /// `bar.distinct_of`: the bar this one was marked distinct from (sql/0003).
    pub distinct_of: Option<BarId>,
    /// `bar.version` (sql/0003).
    pub version: Version,
}

/// True when `a` and `b` are different bars with the same FR-102 key.
pub fn matches(a: &DupBarRow, b: &DupBarRow) -> bool {
    a.id != b.id
        && a.supplier_party_id == b.supplier_party_id
        && a.brand_norm == b.brand_norm
        && a.bar_no.is_some()
        && a.bar_no == b.bar_no
}

/// FR-102 flag: `bar` matches some bar in `others` and has not been marked distinct.
pub fn is_flagged(bar: &DupBarRow, others: &[DupBarRow]) -> bool {
    bar.distinct_of.is_none() && others.iter().any(|o| matches(bar, o))
}

/// Bar reads and writes in the caller's txn. The SQL implementation is wired in core-bin.
pub trait DupBarStore: Send + Sync {
    /// `select ... from bar where id = $1 for update`; `None` when the id is unknown.
    fn load_for_update(
        &self,
        tx: &mut Box<dyn Tx>,
        id: BarId,
    ) -> impl Future<Output = Result<Option<DupBarRow>, Error>> + Send;

    /// Other bars with `bar`'s (`supplier_party_id`, `brand_norm`, `bar_no`), ascending `id`.
    fn list_matches(
        &self,
        tx: &mut Box<dyn Tx>,
        bar: &DupBarRow,
    ) -> impl Future<Output = Result<Vec<DupBarRow>, Error>> + Send;

    /// `update bar set distinct_of = $2, version = $4, updated_at = $5 where id = $1 and version = $3`;
    /// `false` when no row was updated because the version changed.
    fn set_distinct_of(
        &self,
        tx: &mut Box<dyn Tx>,
        id: BarId,
        distinct_of: BarId,
        expected: Version,
        next: Version,
        at: UtcTime,
    ) -> impl Future<Output = Result<bool, Error>> + Send;
}

/// Mark-distinct write behind `StockService::dup_bar`; the M10 impl delegates to it.
pub struct DupBarService<S> {
    db: Arc<dyn Db>,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
    store: S,
}

impl<S: DupBarStore> DupBarService<S> {
    /// Builds the service from its ports and store.
    pub fn new(
        db: Arc<dyn Db>,
        ledger: Arc<dyn Ledger>,
        clock: Arc<dyn Clock>,
        store: S,
    ) -> DupBarService<S> {
        DupBarService {
            db,
            ledger,
            clock,
            store,
        }
    }

    /// `POST /bars/{id}/same-distinct`: marks bar `id` distinct from its matches in one txn.
    /// Every `Err` drops the txn without commit, so nothing is written (04-lld/00-error-codes §3).
    pub async fn dup_bar(&self, ctx: &WriteCtx, id: BarId, bars: Vec<BarIn>) -> Result<(), Error> {
        let mut tx = self.db.tx().await?;
        let bar = self
            .store
            .load_for_update(&mut tx, id)
            .await?
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "bar not found"))?;
        validate(&bar, &bars)?;
        let lowest = self
            .store
            .list_matches(&mut tx, &bar)
            .await?
            .iter()
            .filter(|o| matches(&bar, o))
            .map(|o| o.id)
            .min()
            .ok_or_else(|| validation("bars", "no_duplicate"))?;
        let next = bar
            .version
            .next()
            .map_err(|_| Error::new(ErrorCode::Internal, "bar version overflow"))?;
        let at = self.clock.now_utc();
        if !self
            .store
            .set_distinct_of(&mut tx, id, lowest, bar.version, next, at)
            .await?
        {
            return Err(Error::new(ErrorCode::VersionStale, "bar changed"));
        }
        let mut event = NewEvent::new(
            at,
            ctx.actor.clone(),
            ctx.source,
            "bar.distinct",
            "bar",
            id.get().to_string(),
            next,
        );
        event.msg_id = ctx.msg_id.clone();
        event.before = Some(distinct_json(bar.distinct_of));
        event.after = Some(distinct_json(Some(lowest)));
        self.ledger.append(&mut tx, event).await?;
        tx.commit().await
    }
}

/// Input checks: `bars` not empty, bar `id` has a `bar_no`, each `bars[i].bar_no` equals it exactly.
fn validate(bar: &DupBarRow, bars: &[BarIn]) -> Result<(), Error> {
    if bars.is_empty() {
        return Err(validation("bars", "min_items"));
    }
    let Some(bar_no) = &bar.bar_no else {
        return Err(validation("bar_no", "required"));
    };
    let mut err = Error::new(ErrorCode::Validation, "bar_no differs from the bar's");
    for (i, b) in bars.iter().enumerate() {
        if &b.bar_no != bar_no {
            err.fields
                .push(FieldErr::new(format!("bars[{i}].bar_no"), "mismatch"));
        }
    }
    if err.fields.is_empty() {
        Ok(())
    } else {
        Err(err)
    }
}

fn validation(path: &'static str, rule: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, rule);
    err.fields.push(FieldErr::new(path, rule));
    err
}

/// Event `before`/`after` JSON object text for `distinct_of`.
fn distinct_json(distinct_of: Option<BarId>) -> String {
    match distinct_of {
        Some(id) => format!(r#"{{"distinct_of":{}}}"#, id.get()),
        None => r#"{"distinct_of":null}"#.to_string(),
    }
}

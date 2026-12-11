//! `StockService` on Postgres: receipt and tolerance over `PgReceiptStore`, dup bar over
//! `PgDupBarStore`, and `patch_bar` (CR-049; 04-lld/00-contracts-api §4).

use std::fmt::Write as _;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use smallvec::SmallVec;
use sqlx::{PgPool, Row};
use toolaah_ports::{
    Bar, BarIn, BarPatch, Clock, Db, Error, ErrorCode, FieldErr, Ledger, NewEvent, Param,
    StockService, UnitQty, WriteCtx,
};
use toolaah_types::{BarId, CommodityId, Qty, ReceiptId, TradeId, Version};

use super::{LOCK_BAR, PgDupBarStore, PgReceiptStore, map};
use crate::dup_bar::DupBarService;
use crate::receipt::{ReceiptService, ReceiptStore};

/// M10 `StockService` adapter; U2.00z wires it from `Deps` plus `PgDb::reads()`.
pub struct PgStockService {
    db: Arc<dyn Db>,
    ledger: Arc<dyn Ledger>,
    clock: Arc<dyn Clock>,
    reads: PgPool,
    commodities: PgReceiptStore,
    receipts: ReceiptService<PgReceiptStore>,
    dup_bars: DupBarService<PgDupBarStore>,
}

impl PgStockService {
    /// Builds the service; reads the commodity map once from `reads`.
    pub async fn load(
        db: Arc<dyn Db>,
        ledger: Arc<dyn Ledger>,
        clock: Arc<dyn Clock>,
        reads: PgPool,
    ) -> Result<PgStockService, Error> {
        let commodities =
            PgReceiptStore::load(Arc::clone(&db), Arc::clone(&clock), reads.clone()).await?;
        let dup_bars = DupBarService::new(
            Arc::clone(&db),
            Arc::clone(&ledger),
            Arc::clone(&clock),
            PgDupBarStore::new(reads.clone()),
        );
        Ok(PgStockService {
            db,
            ledger,
            clock,
            reads,
            receipts: ReceiptService::new(commodities.clone()),
            commodities,
            dup_bars,
        })
    }

    /// `PATCH /bars/{id}` in one txn; every `Err` drops it without commit, so nothing is written.
    /// Lock order: bar, allocation (read only), then `ledger_head` in `Ledger::append`
    /// (04-lld/00-contracts-db-ledger §3).
    async fn patch(
        &self,
        ctx: &WriteCtx,
        id: BarId,
        expected: Version,
        patch: BarPatch,
    ) -> Result<Bar, Error> {
        if patch.bar_no.is_none() && patch.weight.is_none() {
            return Err(Error::new(ErrorCode::Validation, "patch has no fields"));
        }
        let mut tx = self.db.tx().await?;
        if tx
            .fetch_i64(LOCK_BAR, &[Param::I64(id.get())])
            .await?
            .is_none()
        {
            return Err(Error::new(ErrorCode::NotFound, "bar not found"));
        }
        let row =
            sqlx::query("select bar_no, weight, commodity_id, version from bar where id = $1")
                .bind(id.get())
                .fetch_optional(&self.reads)
                .await
                .map_err(map)?
                .ok_or_else(|| {
                    Error::new(
                        ErrorCode::Internal,
                        "locked bar not found on the reads pool",
                    )
                })?;
        let stored_no: Option<String> = row.try_get("bar_no").map_err(map)?;
        let stored_weight: i64 = row.try_get("weight").map_err(map)?;
        let commodity_id = CommodityId::new(row.try_get("commodity_id").map_err(map)?);
        let version = Version::new(row.try_get("version").map_err(map)?);
        let commodity = self
            .commodities
            .commodity(commodity_id)
            .ok_or_else(|| Error::new(ErrorCode::Internal, "bar commodity not loaded"))?;

        if version != expected {
            return Err(Error::new(ErrorCode::VersionStale, "bar changed"));
        }
        if tx
            .fetch_i64(
                "select id from allocation where bar_id = $1 and state <> 'REVERSED' \
                 order by id limit 1",
                &[Param::I64(id.get())],
            )
            .await?
            .is_some()
        {
            return Err(Error::new(
                ErrorCode::BarAllocated,
                "bar has a live allocation",
            ));
        }
        if let Some(no) = &patch.bar_no
            && no.trim().is_empty()
        {
            return Err(validation("bar_no", "required"));
        }
        if let Some(weight) = &patch.weight {
            if weight.unit_code != commodity.base_unit {
                return Err(validation("weight", "unit must be the commodity base unit"));
            }
            let diff = Qty::from_e4(stored_weight)
                .checked_sub(weight.value)
                .map_err(|_| validation("weight", "weight out of range"))?;
            self.receipts.tolerance(
                commodity_id,
                &UnitQty::new(diff, commodity.base_unit.as_str()),
            )?;
        }
        // FR-51: every bar keeps a bar no.; a stored null is only replaced by a patch.
        let Some(bar_no) = patch.bar_no.clone().or_else(|| stored_no.clone()) else {
            return Err(validation("bar_no", "required"));
        };
        let weight = patch
            .weight
            .as_ref()
            .map_or(stored_weight, |w| w.value.e4());
        let next = version
            .next()
            .map_err(|_| Error::new(ErrorCode::Internal, "bar version overflow"))?;
        let at = self.clock.now_utc();
        let n = tx
            .execute(
                "update bar set bar_no = $2, weight = $3, version = $5, \
                 updated_at = timestamptz 'epoch' + $6 * interval '1 microsecond' \
                 where id = $1 and version = $4",
                &[
                    Param::I64(id.get()),
                    Param::Text(bar_no.clone().into()),
                    Param::I64(weight),
                    Param::I64(i64::from(expected.get())),
                    Param::I64(i64::from(next.get())),
                    Param::I64(at.unix_micros()),
                ],
            )
            .await?;
        if n != 1 {
            return Err(Error::new(ErrorCode::VersionStale, "bar changed"));
        }

        let patched_no = patch.bar_no.is_some();
        let patched_weight = patch.weight.is_some();
        let mut event = NewEvent::new(
            at,
            ctx.actor.clone(),
            ctx.source,
            "bar.patch",
            "bar",
            id.get().to_string(),
            next,
        );
        event.msg_id = ctx.msg_id.clone();
        event.before = Some(patch_json(
            patched_no.then_some(stored_no.as_deref()),
            patched_weight.then_some(stored_weight),
        ));
        event.after = Some(patch_json(
            patched_no.then_some(Some(bar_no.as_str())),
            patched_weight.then_some(weight),
        ));
        self.ledger.append(&mut tx, event).await?;
        tx.commit().await?;
        Ok(Bar::new(
            id,
            bar_no,
            UnitQty::new(Qty::from_e4(weight), commodity.base_unit),
            next,
        ))
    }
}

fn validation(path: &'static str, rule: &'static str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, rule);
    err.fields = SmallVec::from_iter([FieldErr::new(path, rule)]);
    err
}

/// Event `before`/`after` JSON object text holding only the patched fields.
fn patch_json(bar_no: Option<Option<&str>>, weight: Option<i64>) -> String {
    let mut out = String::from("{");
    if let Some(no) = bar_no {
        out.push_str(r#""bar_no":"#);
        match no {
            Some(s) => json_str(&mut out, s),
            None => out.push_str("null"),
        }
    }
    if let Some(w) = weight {
        if bar_no.is_some() {
            out.push(',');
        }
        let _ = write!(out, r#""weight":{w}"#);
    }
    out.push('}');
    out
}

/// Appends `s` as a JSON string literal.
fn json_str(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str(r#"\""#),
            '\\' => out.push_str(r"\\"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

// Written out as the `async_trait` expansion, as `impl Tx for PgTx` does: `async-trait` is only a
// dev-dependency of this crate.
impl StockService for PgStockService {
    fn receipt<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        trade_id: TradeId,
        bars: Vec<BarIn>,
    ) -> Pin<Box<dyn Future<Output = Result<ReceiptId, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.receipts.receipt(ctx, trade_id, bars))
    }

    fn tolerance(&self, commodity_id: CommodityId, weight: &UnitQty) -> Result<(), Error> {
        self.receipts.tolerance(commodity_id, weight)
    }

    fn dup_bar<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: BarId,
        bars: Vec<BarIn>,
    ) -> Pin<Box<dyn Future<Output = Result<(), Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.dup_bars.dup_bar(ctx, id, bars))
    }

    fn patch_bar<'life0, 'life1, 'async_trait>(
        &'life0 self,
        ctx: &'life1 WriteCtx,
        id: BarId,
        expected: Version,
        patch: BarPatch,
    ) -> Pin<Box<dyn Future<Output = Result<Bar, Error>> + Send + 'async_trait>>
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(self.patch(ctx, id, expected, patch))
    }
}

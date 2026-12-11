#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing, clippy::float_arithmetic)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]
//! U1.41 M18 extra/short: bill extra delivered weight, open the carry/settle ask on a short final
//! delivery (03-hld-modules §2 M18 `DeliveryService::extra_short`; FR-55, FR-56; CR-035).
//!
//! Flow of [`ExtraShort::extra_short`], all in one transaction:
//! 1. `delivered <= 0` is `VALIDATION`; no port is called.
//! 2. `Db::tx()`, then [`ExtraShortStore::lock_trade`] locks the trade `FOR UPDATE`. The lock order puts
//!    `trade` first (`contracts/sql/lock_order.txt`; ADR-017).
//! 3. Unknown trade is `NOT_FOUND`; void, already settled or a different unit is `VALIDATION`; a rate
//!    basis <= 0 is `INTERNAL`.
//! 4. Delivered above the trade qty (FR-55, final or not): the extra is billed at the invoice
//!    extra-weight rate, or the delivery-day rate when there is none. Delivered below the trade qty on
//!    the final delivery (FR-56, decided by [`is_fr56_final_short`], the rule U2.62 also selects net
//!    members by): [`net_member::is_net_member`] reads the trade's delivery-net membership in the same
//!    transaction. A member (CR-060) opens no per-trade ask and commits with nothing written; it is
//!    settled per net (04-lld/12-delta-v061-data.md §0 "a trade is never both"; -txn.md §3 step 9 "No
//!    per-trade FR-56 ask for members"). A non-member gets [`CarrySettleAskHook::open_ask`], the
//!    carry/settle ask for the short, then `Tx::commit`; the trade stays open, with no credit and no
//!    save (CR-035; 04-lld/10-delta-v053-txn.md §1, §3). A read error drops the transaction. Exact, or
//!    short and not final (FR-17), writes nothing and drops the transaction.
//! 5. No `closed_short_at` stamp here: the CR-034 stamp belongs to the FR-159 settle, and a net
//!    member's stamp to the U2.64 net settle ([`net_settle_stamp`]; CR-060).
//! 6. FR-55 only: [`ExtraShortStore::save`] then `Tx::commit`. Any error drops the transaction
//!    uncommitted, so it writes nothing (04-lld/00-error-codes §3).
//!
//! Amounts are the exact [`ExactMoney`] from [`value_at_rate`] (FR-77), never rounded here: FR-45
//! rounds once, on the final document. No delivery status is written; a short final delivery leaves
//! the trade open and awaiting a decision, which is the OPEN ask (04-lld/10-delta-v053-data.md). Buy
//! and sell follow the same path.
//!
//! Storage is the [`ExtraShortStore`] seam. U2.06 implements it in SQL and appends the M02 ledger
//! event from the `WriteCtx`, last, in the same transaction (ADR-017). The frozen schema
//! (`contracts/sql/0003_trade_stock_alloc.sql`) has no place yet for an extra bill, a credit or an
//! invoice extra-weight rate. `trade_delivery_v.closed_short` comes from the `closed_short_at` stamp
//! (CR-034; 0209, U2.54).
//!
//! `handover` (U1.40) and the joint `impl DeliveryService` live elsewhere; this module only provides
//! the inherent method the joint impl delegates to.

pub mod carry_settle_ask_hook;
pub mod closed_short_stamp;
pub mod net_member;
pub mod net_settle_stamp;

use std::cmp::Ordering;
use std::sync::Arc;

use async_trait::async_trait;
use carry_settle_ask_hook::CarrySettleAskHook;
use toolaah_ports::{Db, Error, ErrorCode, FieldErr, Side, Tx, UnitQty, WriteCtx};
use toolaah_types::{ExactMoney, Money, Qty, TradeId, TypesError, Version, value_at_rate};

/// The locked trade as read by [`ExtraShortStore::lock_trade`] (sql/0003 `trade`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TradeRow {
    /// Trade id.
    pub id: TradeId,
    /// Buy or sell; not matched on.
    pub side: Side,
    /// Traded quantity and its unit.
    pub qty: UnitQty,
    /// Trade rate in paise per `rate_basis`; `None` when the trade is not priced.
    pub rate: Option<Money>,
    /// Rate basis in `qty.unit_code` (FR-77).
    pub rate_basis: Qty,
    /// The trade is void.
    pub void: bool,
    /// An extra bill or a short close is already saved for this trade.
    pub settled: bool,
    /// Row version at lock time.
    pub version: Version,
}

/// Rates that may bill an extra, in paise per the trade's `rate_basis` (FR-55).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtraRates {
    /// Invoice extra-weight rate (R2 in FR-55).
    pub invoice_extra: Option<Money>,
    /// Delivery-day rate; the store chooses the delivery day.
    pub delivery_day: Option<Money>,
}

/// Which rate billed an extra (FR-55).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RateSource {
    /// The invoice extra-weight rate.
    InvoiceExtra,
    /// The delivery-day rate, used when there is no invoice extra-weight rate.
    DeliveryDay,
}

/// Bill for delivered weight above the trade quantity (FR-55).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtraBill {
    /// Trade id.
    pub trade_id: TradeId,
    /// `delivered - qty`.
    pub extra_qty: Qty,
    /// Rate billed, paise per the trade's `rate_basis`.
    pub rate: Money,
    /// Where `rate` came from.
    pub rate_source: RateSource,
    /// Exact `extra_qty` at `rate`, unrounded (FR-45).
    pub amount: ExactMoney,
    /// Trade version seen at lock time.
    pub expected_version: Version,
}

/// Close of a trade whose final delivery is short, with a credit at the trade rate (FR-56).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortClose {
    /// Trade id.
    pub trade_id: TradeId,
    /// `qty - delivered`.
    pub short_qty: Qty,
    /// Trade rate credited, paise per the trade's `rate_basis`.
    pub rate: Money,
    /// Exact `short_qty` at `rate`, unrounded (FR-45).
    pub amount: ExactMoney,
    /// Trade version seen at lock time.
    pub expected_version: Version,
}

/// What [`ExtraShortStore::save`] writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settlement {
    /// Extra weight bill (FR-55).
    Extra(ExtraBill),
    /// Short close and credit (FR-56).
    Short(ShortClose),
}

/// Storage seam for extra/short; U2.06 implements it in SQL. All calls run in the caller's transaction.
#[async_trait]
pub trait ExtraShortStore: Send + Sync {
    /// Locks the trade row `FOR UPDATE`; `None` when it does not exist.
    async fn lock_trade(
        &self,
        tx: &mut Box<dyn Tx>,
        id: TradeId,
    ) -> Result<Option<TradeRow>, Error>;
    /// The invoice extra-weight rate and the delivery-day rate that apply to the trade.
    async fn extra_rates(&self, tx: &mut Box<dyn Tx>, id: TradeId) -> Result<ExtraRates, Error>;
    /// Saves the bill, or the close and credit together; `VERSION_STALE` if the trade's version is not
    /// `expected_version`. The implementation appends the M02 ledger event from `ctx` last (ADR-017).
    async fn save(&self, tx: &mut Box<dyn Tx>, ctx: &WriteCtx, s: &Settlement)
    -> Result<(), Error>;
}

/// The FR-56 final short: the final delivery and `delivered` below `trade_qty`. `extra_short` and the
/// U2.62 net-member selection share this one rule (CR-060).
pub fn is_fr56_final_short(trade_qty: Qty, delivered: Qty, is_final: bool) -> bool {
    is_final && delivered < trade_qty
}

/// The extra/short step behind `DeliveryService::extra_short`.
pub struct ExtraShort<S: ExtraShortStore> {
    store: S,
    db: Arc<dyn Db>,
    ask_hook: Arc<dyn CarrySettleAskHook>,
}

fn field_err(
    code: ErrorCode,
    detail: &'static str,
    path: &'static str,
    rule: &'static str,
) -> Error {
    let mut e = Error::new(code, detail);
    e.fields.push(FieldErr::new(path, rule));
    e
}

fn types_err(e: TypesError) -> Error {
    match e {
        TypesError::Overflow => field_err(
            ErrorCode::Validation,
            "delivered weight out of range",
            "delivered",
            "overflow",
        ),
        other => Error::new(ErrorCode::Internal, other.to_string()),
    }
}

impl<S: ExtraShortStore> ExtraShort<S> {
    /// Builds the step over a store, the database and the carry/settle ask hook.
    pub fn new(store: S, db: Arc<dyn Db>, ask_hook: Arc<dyn CarrySettleAskHook>) -> ExtraShort<S> {
        ExtraShort {
            store,
            db,
            ask_hook,
        }
    }

    /// Bills an extra, or opens the carry/settle ask for a short final delivery, for `trade_id` (FR-55,
    /// FR-56, CR-035); same signature as `DeliveryService::extra_short`. `delivered` is the total
    /// delivered weight in the trade's unit.
    pub async fn extra_short(
        &self,
        ctx: &WriteCtx,
        trade_id: TradeId,
        delivered: UnitQty,
        is_final: bool,
    ) -> Result<(), Error> {
        if delivered.value.e4() <= 0 {
            return Err(field_err(
                ErrorCode::Validation,
                "delivered weight must be positive",
                "delivered",
                "positive",
            ));
        }
        let mut tx = self.db.tx().await?;
        let row = self
            .store
            .lock_trade(&mut tx, trade_id)
            .await?
            .ok_or_else(|| Error::new(ErrorCode::NotFound, "trade not found"))?;
        if row.void {
            return Err(field_err(
                ErrorCode::Validation,
                "trade is void",
                "trade_id",
                "void",
            ));
        }
        if row.settled {
            return Err(field_err(
                ErrorCode::Validation,
                "extra or short already settled for this trade",
                "trade_id",
                "already_settled",
            ));
        }
        if delivered.unit_code != row.qty.unit_code {
            return Err(field_err(
                ErrorCode::Validation,
                "delivered unit differs from the trade unit",
                "delivered.unit_code",
                "unit_mismatch",
            ));
        }
        if row.rate_basis.e4() <= 0 {
            return Err(Error::new(ErrorCode::Internal, "trade rate basis <= 0"));
        }

        if is_fr56_final_short(row.qty.value, delivered.value, is_final) {
            let short_qty = row
                .qty
                .value
                .checked_sub(delivered.value)
                .map_err(types_err)?;
            // CR-060: a net member is settled per net, never by a per-trade ask.
            if net_member::is_net_member(&mut tx, trade_id).await? {
                return tx.commit().await;
            }
            // CR-035: open the ask in this transaction; `Opened` and `AlreadyOpen` both commit.
            self.ask_hook
                .open_ask(&mut tx, ctx, trade_id, short_qty)
                .await?;
            return tx.commit().await;
        }

        let settlement = match delivered.value.cmp(&row.qty.value) {
            Ordering::Greater => {
                let extra_qty = delivered
                    .value
                    .checked_sub(row.qty.value)
                    .map_err(types_err)?;
                let rates = self.store.extra_rates(&mut tx, trade_id).await?;
                let (rate, rate_source) = match (rates.invoice_extra, rates.delivery_day) {
                    (Some(r), _) => (r, RateSource::InvoiceExtra),
                    (None, Some(r)) => (r, RateSource::DeliveryDay),
                    (None, None) => {
                        return Err(field_err(
                            ErrorCode::Validation,
                            "no invoice extra-weight or delivery-day rate",
                            "rate",
                            "required",
                        ));
                    }
                };
                let amount = value_at_rate(extra_qty, rate, row.rate_basis).map_err(types_err)?;
                Settlement::Extra(ExtraBill {
                    trade_id,
                    extra_qty,
                    rate,
                    rate_source,
                    amount,
                    expected_version: row.version,
                })
            }
            // Exact, or short and not final: nothing to write; dropping `tx` releases the lock.
            Ordering::Equal | Ordering::Less => return Ok(()),
        };

        self.store.save(&mut tx, ctx, &settlement).await?;
        tx.commit().await
    }
}

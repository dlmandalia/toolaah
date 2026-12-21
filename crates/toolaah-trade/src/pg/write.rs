//! `Writer`: the one-transaction trade insert and version-checked update every store and the
//! adapter share (04-lld/00-contracts-db-ledger §3; contracts/sql/lock_order.txt).
//!
//! CR-185 (D-665): a create / `more` insert and an edit / `side_fix` / `total` update also insert
//! one `reallot` outbox row `{"trade_id", "version"}` (the written version) after the trade
//! statements and before `Ledger::append`, so `outbox` is locked before `ledger_head`. `fix` and
//! `cancel` insert none; a no-op patch, `Missing`, `Stale` and any error leave none (no txn, or
//! the dropped one).
//!
//! CR-189 (D-669): `Writer::read` reports the derived `reallot_state` by the M12 rule (`PENDING`
//! while a `reallot` outbox row for the trade at or above its version is `NEW` or `CLAIMED`, else
//! `DONE`). `toolaah-trade` does not depend on `toolaah-alloc`, so [`REALLOT_PENDING_SQL`] is the
//! same statement as its `pg::reallot` `PENDING`; the core-bin test
//! `cr189_reallot_state_pending_rule_in_both_readers` pins the two to one rule.

use sqlx::{PgConnection, Postgres, Transaction};
use toolaah_ports::{
    Error, ErrorCode, NewEvent, PriceState, ReallotState, Side, Source, Trade, TradeCreate,
    TradePatch, Tx, WriteCtx,
};
use toolaah_types::{CommodityId, Money, Qty, TradeId, Version};

use super::error::{internal, map, validation};
use super::handle::PgTrade;
use super::ledger_tx::LedgerTx;
use super::rows::{
    LOCK_SQL, READ_SQL, TradeRow, date_parts, fetch, price_state_text, pricing_text, side_text,
    source_text, trade_row,
};

type PgTxn = Transaction<'static, Postgres>;

/// First key of the trade-serial advisory lock (the M09 namespace); the second is the group.
const SERIAL_LOCK_NS: i32 = 9;

const SERIAL_LOCK_SQL: &str = "SELECT pg_advisory_xact_lock($1, $2)";

const NEXT_SERIAL_SQL: &str =
    "SELECT coalesce(max(serial), 0) + 1 FROM trade WHERE commodity_id = $1 AND side = $2";

const PARTY_TDS_SQL: &str = "SELECT tds_rate_bp FROM party WHERE id = $1";

const BASE_UNIT_SQL: &str = "SELECT base_unit FROM commodity WHERE id = $1";

/// `ref` is set from the id in the same transaction; until then a per-transaction placeholder
/// keeps `ref` unique without `nextval` or a sequence grant.
const INSERT_SQL: &str = "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, \
     commodity_id, qty, qty_packages, premium_paise, mcx_paise, gst_incl_price_paise, \
     spot_usd_oz_e4, spot_prem_usd_oz_e4, fx_usd_inr_e4, duty_inr_per_unit_paise, tax_profile, \
     promised_date, price_state, serial, ref, source, src_msg_id, trade_day, dup_key, dup_ord, \
     version) \
     VALUES ($1, $2, $3, $4, $5, $6, NULL, $7, $8, $9, $10, $11, $12, $13, \
     jsonb_build_object('tds_rate_bp', $14::int), make_date($15, $16, $17), $18, $19, \
     'T-tmp-' || txid_current()::text, $20, $21, make_date($22, $23, $24), $25, 0, 1) \
     RETURNING id";

/// `T-` plus the id, zero-padded to 4 digits; longer ids are never cut.
const SET_REF_SQL: &str = "UPDATE trade SET ref = 'T-' || lpad(id::text, greatest(length(id::text), 4), '0') \
     WHERE id = $1";

const SET_QTY_SQL: &str = "UPDATE trade SET qty = $2, qty_packages = $3, version = version + 1, \
     updated_at = now() WHERE id = $1";

const FIX_SQL: &str = "UPDATE trade SET mcx_paise = $2, price_state = 'OPEN_PRICED', \
     version = version + 1, updated_at = now() WHERE id = $1";

const CANCEL_SQL: &str =
    "UPDATE trade SET void = true, version = version + 1, updated_at = now() WHERE id = $1";

/// The re-allot trigger of a written trade (CR-185); the `reallot` worker parses this payload.
const REALLOT_SQL: &str = "INSERT INTO outbox (kind, payload) VALUES ('reallot', \
     jsonb_build_object('trade_id', $1::bigint, 'version', $2::bigint))";

/// `reallot_state` has no column: PENDING while a `reallot` outbox row for trade `$1` at or above
/// version `$2` is not yet done (the M12 rule, `toolaah-alloc` `pg::reallot`).
const REALLOT_PENDING_SQL: &str = "SELECT EXISTS (SELECT 1 FROM outbox \
     WHERE kind = 'reallot' AND state IN ('NEW', 'CLAIMED') \
     AND (payload->>'trade_id')::bigint = $1 AND (payload->>'version')::int >= $2)";

/// Writes only the bound non-NULL values; `serial` is set only when the group changes.
const PATCH_SQL: &str = "UPDATE trade SET side = coalesce($2, side), \
     pricing_type = coalesce($3, pricing_type), trade_type = coalesce($4, trade_type), \
     counterparty_id = coalesce($5, counterparty_id), commodity_id = coalesce($6, commodity_id), \
     qty = coalesce($7, qty), premium_paise = coalesce($8, premium_paise), \
     mcx_paise = coalesce($9, mcx_paise), \
     gst_incl_price_paise = coalesce($10, gst_incl_price_paise), \
     duty_inr_per_unit_paise = coalesce($11, duty_inr_per_unit_paise), \
     spot_usd_oz_e4 = coalesce($12, spot_usd_oz_e4), \
     spot_prem_usd_oz_e4 = coalesce($13, spot_prem_usd_oz_e4), \
     fx_usd_inr_e4 = coalesce($14, fx_usd_inr_e4), \
     promised_date = coalesce(make_date($15, $16, $17), promised_date), \
     serial = coalesce($18, serial), version = version + 1, updated_at = now() WHERE id = $1";

/// The column change of one version-checked update.
pub(super) enum Change {
    /// `total`: `qty` and `qty_packages`.
    Qty { qty: Qty, peti: u32 },
    /// Whole fix: `mcx_paise` and `OPEN_PRICED`.
    Fix { mcx: Money },
    /// Whole cancel: `void`.
    Cancel,
    /// `edit` / `side_fix`: the `Some` fields.
    Patch(Box<TradePatch>),
}

/// Result of a version-checked update.
pub(super) enum Outcome {
    /// No trade with this id; nothing written.
    Missing,
    /// The stored version is not the expected one; nothing written.
    Stale,
    /// Written; the trade at the next version.
    Written(Box<Trade>),
}

/// The handle plus the request's `WriteCtx`, for the event row.
pub(super) struct Writer {
    pub(super) h: PgTrade,
    pub(super) ctx: WriteCtx,
}

impl Writer {
    async fn begin(&self) -> Result<PgTxn, Error> {
        self.h
            .pool
            .begin_with("BEGIN ISOLATION LEVEL READ COMMITTED")
            .await
            .map_err(map)
    }

    /// One trade by id outside any transaction, as a read: `reallot_state` is derived from the
    /// outbox at the trade's version by [`REALLOT_PENDING_SQL`] (CR-189).
    pub(super) async fn read(
        &self,
        sql: &'static str,
        id: TradeId,
    ) -> Result<Option<TradeRow>, Error> {
        let Some(row) = fetch(&self.h.pool, sql, id).await? else {
            return Ok(None);
        };
        let mut read = trade_row(&row, ReallotState::Done)?;
        let pending: bool = sqlx::query_scalar(REALLOT_PENDING_SQL)
            .bind(id.get())
            .bind(read.trade.version.get())
            .fetch_one(&self.h.pool)
            .await
            .map_err(map)?;
        if pending {
            read.trade.reallot_state = ReallotState::Pending;
        }
        Ok(Some(read))
    }

    /// Appends the event through the `Ledger` port on the boxed transaction, then commits.
    /// Every domain statement has run, so `ledger_head` is the last lock taken.
    async fn finish(
        &self,
        tx: PgTxn,
        action: &'static str,
        before: Option<String>,
        after: &TradeRow,
    ) -> Result<(), Error> {
        let mut event = NewEvent::new(
            self.h.clock.now_utc(),
            self.ctx.actor.clone(),
            self.ctx.source,
            action,
            "trade",
            after.trade.id.get().to_string(),
            after.trade.version,
        );
        event.before = before;
        event.after = Some(after.json.clone());
        event.msg_id = self.ctx.msg_id.clone();
        let mut tx: Box<dyn Tx> = Box::new(LedgerTx::new(tx));
        self.h.ledger.append(&mut tx, event).await?;
        tx.commit().await
    }

    /// Inserts one trade (serial, ref, tax snapshot, dup key, `reallot` row, event, commit) and
    /// returns it.
    pub(super) async fn insert(
        &self,
        body: &TradeCreate,
        price_state: PriceState,
        source: Source,
        src_msg_id: Option<&str>,
        action: &'static str,
    ) -> Result<Trade, Error> {
        let side = side_text(body.side)?;
        let pricing = pricing_text(body.pricing_type)?;
        let state = price_state_text(price_state)?;
        let source = source_text(source)?;
        let day = self.h.clock.today_ist();
        let dup_key = self.h.idem.dup_key(
            body.counterparty_id,
            body.commodity_id,
            body.qty.value,
            body.premium_paise,
            day,
        );
        let (py, pm, pd) = date_parts(body.promised_date);
        let (dy, dm, dd) = date_parts(Some(day));

        let mut tx = self.begin().await?;
        lock_group(&mut tx, body.commodity_id, body.side).await?;
        let tds: Option<i32> = sqlx::query_scalar(PARTY_TDS_SQL)
            .bind(body.counterparty_id.get())
            .fetch_optional(&mut *tx)
            .await
            .map_err(map)?;
        let tds = tds.ok_or_else(|| validation("counterparty_id", "unknown"))?;
        let base = base_unit(&mut tx, body.commodity_id).await?;
        if body.qty.unit_code != base {
            return Err(validation("qty.unit_code", "base_unit"));
        }
        let serial = next_serial(&mut tx, body.commodity_id, side).await?;
        let id: i64 = sqlx::query_scalar(INSERT_SQL)
            .bind(side)
            .bind(body.trade_type.as_str())
            .bind(pricing)
            .bind(body.counterparty_id.get())
            .bind(body.commodity_id.get())
            .bind(body.qty.value.e4())
            .bind(body.premium_paise.map(Money::paise))
            .bind(body.mcx_paise.map(Money::paise))
            .bind(body.gst_incl_price_paise.map(Money::paise))
            .bind(body.spot_usd_oz_e4)
            .bind(body.spot_prem_usd_oz_e4)
            .bind(body.fx_usd_inr_e4)
            .bind(body.duty_inr_per_unit_paise.map(Money::paise))
            .bind(tds)
            .bind(py)
            .bind(pm)
            .bind(pd)
            .bind(state)
            .bind(serial)
            .bind(source)
            .bind(src_msg_id)
            .bind(dy)
            .bind(dm)
            .bind(dd)
            .bind(dup_key.as_slice())
            .fetch_one(&mut *tx)
            .await
            .map_err(map)?;
        let id = TradeId::new(id);
        sqlx::query(SET_REF_SQL)
            .bind(id.get())
            .execute(&mut *tx)
            .await
            .map_err(map)?;
        let after = written(&mut tx, id).await?;
        reallot(&mut tx, &after).await?;
        self.finish(tx, action, None, &after).await?;
        Ok(after.trade)
    }

    /// Locks the trade, checks `expected`, applies `change`, inserts the `reallot` row (`Qty` and
    /// `Patch` only), appends the event and commits.
    /// `regroup` is the new (`commodity_id`, `side`) when the trade moves group: its advisory
    /// lock comes before the row lock and the row takes that group's next serial.
    pub(super) async fn update(
        &self,
        id: TradeId,
        expected: Version,
        action: &'static str,
        regroup: Option<(CommodityId, Side)>,
        change: Change,
    ) -> Result<Outcome, Error> {
        let mut tx = self.begin().await?;
        if let Some((commodity, side)) = regroup {
            lock_group(&mut tx, commodity, side).await?;
        }
        let Some(row) = fetch(&mut *tx, LOCK_SQL, id).await? else {
            return Ok(Outcome::Missing);
        };
        let before = trade_row(&row, ReallotState::Done)?;
        if before.trade.version != expected {
            return Ok(Outcome::Stale);
        }
        let serial = match regroup {
            Some((commodity, side)) => {
                Some(next_serial(&mut tx, commodity, side_text(side)?).await?)
            }
            None => None,
        };
        let reallots = matches!(change, Change::Qty { .. } | Change::Patch(_));
        let q = match change {
            Change::Qty { qty, peti } => sqlx::query(SET_QTY_SQL)
                .bind(id.get())
                .bind(qty.e4())
                .bind(i64::from(peti)),
            Change::Fix { mcx } => sqlx::query(FIX_SQL).bind(id.get()).bind(mcx.paise()),
            Change::Cancel => sqlx::query(CANCEL_SQL).bind(id.get()),
            Change::Patch(p) => {
                let p = *p;
                let side = p.side.map(side_text).transpose()?;
                let pricing = p.pricing_type.map(pricing_text).transpose()?;
                let (py, pm, pd) = date_parts(p.promised_date);
                sqlx::query(PATCH_SQL)
                    .bind(id.get())
                    .bind(side)
                    .bind(pricing)
                    .bind(p.trade_type)
                    .bind(p.counterparty_id.map(|v| v.get()))
                    .bind(p.commodity_id.map(|v| v.get()))
                    .bind(p.qty.map(|q| q.value.e4()))
                    .bind(p.premium_paise.map(Money::paise))
                    .bind(p.mcx_paise.map(Money::paise))
                    .bind(p.gst_incl_price_paise.map(Money::paise))
                    .bind(p.duty_inr_per_unit_paise.map(Money::paise))
                    .bind(p.spot_usd_oz_e4)
                    .bind(p.spot_prem_usd_oz_e4)
                    .bind(p.fx_usd_inr_e4)
                    .bind(py)
                    .bind(pm)
                    .bind(pd)
                    .bind(serial)
            }
        };
        q.execute(&mut *tx).await.map_err(map)?;
        let after = written(&mut tx, id).await?;
        if reallots {
            reallot(&mut tx, &after).await?;
        }
        self.finish(tx, action, Some(before.json), &after).await?;
        Ok(Outcome::Written(Box::new(after.trade)))
    }

    /// `edit` / `side_fix`: checks the patch, then [`Self::update`]. An unknown id is
    /// `NOT_FOUND`, another version `VERSION_STALE`; a patch that changes nothing returns the
    /// stored trade with no write, no event and no `reallot` row.
    pub(super) async fn patch(
        &self,
        id: TradeId,
        expected: Version,
        patch: TradePatch,
        action: &'static str,
    ) -> Result<Trade, Error> {
        let cur = self.read(READ_SQL, id).await?.ok_or_else(not_found)?.trade;
        if cur.version != expected {
            return Err(stale());
        }
        let mut same_side = TradePatch::default();
        same_side.side = Some(cur.side);
        if patch == TradePatch::default() || patch == same_side {
            return Ok(cur);
        }
        let side = patch.side.unwrap_or(cur.side);
        let commodity = patch.commodity_id.unwrap_or(cur.commodity_id);
        if patch.qty.is_some() || patch.commodity_id.is_some() {
            let mut conn = self.h.pool.acquire().await.map_err(map)?;
            let base = base_unit(&mut conn, commodity).await?;
            if let Some(q) = &patch.qty
                && q.unit_code != base
            {
                return Err(validation("qty.unit_code", "base_unit"));
            }
        }
        if let Some(party) = patch.counterparty_id {
            let tds: Option<i32> = sqlx::query_scalar(PARTY_TDS_SQL)
                .bind(party.get())
                .fetch_optional(&self.h.pool)
                .await
                .map_err(map)?;
            if tds.is_none() {
                return Err(validation("counterparty_id", "unknown"));
            }
        }
        let regroup =
            (side != cur.side || commodity != cur.commodity_id).then_some((commodity, side));
        match self
            .update(
                id,
                expected,
                action,
                regroup,
                Change::Patch(Box::new(patch)),
            )
            .await?
        {
            Outcome::Missing => Err(not_found()),
            Outcome::Stale => Err(stale()),
            Outcome::Written(t) => Ok(*t),
        }
    }
}

/// The transaction-scoped advisory lock of one (`commodity_id`, `side`) serial group.
async fn lock_group(
    tx: &mut PgConnection,
    commodity: CommodityId,
    side: Side,
) -> Result<(), Error> {
    let sell = match side_text(side)? {
        "sell" => 1,
        _ => 0,
    };
    let key = commodity
        .get()
        .checked_mul(2)
        .and_then(|k| k.checked_add(sell))
        .and_then(|k| i32::try_from(k).ok())
        .ok_or_else(|| internal("commodity id too large for the serial lock"))?;
    sqlx::query(SERIAL_LOCK_SQL)
        .bind(SERIAL_LOCK_NS)
        .bind(key)
        .execute(tx)
        .await
        .map_err(map)?;
    Ok(())
}

async fn next_serial(
    tx: &mut PgConnection,
    commodity: CommodityId,
    side: &str,
) -> Result<i32, Error> {
    sqlx::query_scalar(NEXT_SERIAL_SQL)
        .bind(commodity.get())
        .bind(side)
        .fetch_one(tx)
        .await
        .map_err(map)
}

/// `commodity.base_unit`; an unknown commodity is `VALIDATION` `commodity_id`.
async fn base_unit(conn: &mut PgConnection, commodity: CommodityId) -> Result<String, Error> {
    let base: Option<String> = sqlx::query_scalar(BASE_UNIT_SQL)
        .bind(commodity.get())
        .fetch_optional(conn)
        .await
        .map_err(map)?;
    base.ok_or_else(|| validation("commodity_id", "unknown"))
}

/// The trade as written in this transaction (`reallot_state` `Pending`).
async fn written(tx: &mut PgConnection, id: TradeId) -> Result<TradeRow, Error> {
    let row = fetch(tx, READ_SQL, id)
        .await?
        .ok_or_else(|| internal("written trade not found"))?;
    trade_row(&row, ReallotState::Pending)
}

/// The `reallot` outbox row of `after` at its written version (CR-185).
async fn reallot(tx: &mut PgConnection, after: &TradeRow) -> Result<(), Error> {
    sqlx::query(REALLOT_SQL)
        .bind(after.trade.id.get())
        .bind(i64::from(after.trade.version.get()))
        .execute(tx)
        .await
        .map_err(map)?;
    Ok(())
}

fn not_found() -> Error {
    Error::new(ErrorCode::NotFound, "trade not found")
}

fn stale() -> Error {
    Error::new(ErrorCode::VersionStale, "trade version changed")
}

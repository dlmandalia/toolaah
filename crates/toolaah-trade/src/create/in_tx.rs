//! CR-157 (ADR-049): trade create inside a `Tx` the caller hands in, for the WA write txn.
//!
//! [`create_in_tx`] runs the same create as the REST path (`TradeCreator::create` over
//! `PgCreateStore`): the same `check`, the same `rules::resolve`, and statements that store the
//! same row. The one difference is `qty_packages` (CR-159): bound from `TradeCreate.qty_packages`
//! here, always NULL on the REST path. It never commits or rolls back the `Tx`, and it touches
//! neither `outbox` nor `ledger_head`.
//!
//! # Caller / callee split
//! `create_in_tx` writes the trade and returns it with the ready-built `trade.create`
//! [`NewEvent`]. The caller then, on the same `Tx`:
//! 1. adds its `outbox` rows;
//! 2. calls `Ledger::append(tx, created.event)`, so `ledger_head` is the last lock;
//! 3. sets the claim to DONE;
//! 4. commits.
//!
//! The WA write txn order is therefore claim (`msg_claim`) -> `trade` (dup index) -> `series` ->
//! `outbox` -> `ledger_head` (event append) -> claim DONE, as `contracts/sql/lock_order.txt` ranks
//! them. The trade serial takes no `series` row: it is the per-(`commodity_id`, `side`) advisory
//! lock plus `max(serial)`, as on the REST path. The advisory lock is not a table in
//! `lock_order.txt`, and the `party` and `commodity` reads take no row lock.
//!
//! # Statements
//! In order: the serial-group advisory lock, the party TDS read, the commodity base unit read, the
//! next serial, the trade INSERT, the `ref` update and the `to_jsonb(t)::text` after-image read.
//! Every validation `Err` comes before the INSERT, so a rejected create writes nothing. The `Tx`
//! port binds only `bigint`, `text` and `boolean`, so the dup key is lowercase hex through
//! `decode(.., 'hex')`, each nullable column is a `Bool` flag plus a value
//! (`CASE WHEN $k THEN $v END`) and dates go through `make_date`. A duplicate dup key hits
//! `ON CONFLICT .. DO NOTHING`, so it is `DUPLICATE_HELD` with no statement error and the `Tx`
//! stays usable.

use toolaah_ports::{
    Clock, Error, ErrorCode, Idem, IstDate, NewEvent, Param, PriceState, PricingType, ReallotState,
    Side, Source, Trade, TradeCreate, Tx, WriteCtx,
};
use toolaah_types::{Money, TradeId, Version};

use super::creator::{check, validation};
use super::rules::resolve;

/// First key of the trade-serial advisory lock (the M09 namespace); the second is the group.
const SERIAL_LOCK_NS: i64 = 9;

const SERIAL_LOCK_SQL: &str = "SELECT pg_advisory_xact_lock($1::int, $2::int)";

const PARTY_TDS_SQL: &str = "SELECT tds_rate_bp::bigint FROM party WHERE id = $1";

const BASE_UNIT_SQL: &str = "SELECT base_unit FROM commodity WHERE id = $1";

const NEXT_SERIAL_SQL: &str = "SELECT (coalesce(max(serial), 0) + 1)::bigint FROM trade \
     WHERE commodity_id = $1 AND side = $2";

/// The REST `INSERT_SQL` row with Bool-plus-value nullable binds, plus `qty_packages` (CR-159;
/// REST stores NULL); a held dup key inserts nothing.
const INSERT_SQL: &str = "INSERT INTO trade (side, trade_type, pricing_type, counterparty_id, \
     commodity_id, qty, qty_packages, premium_paise, mcx_paise, gst_incl_price_paise, \
     spot_usd_oz_e4, spot_prem_usd_oz_e4, fx_usd_inr_e4, duty_inr_per_unit_paise, tax_profile, \
     promised_date, price_state, serial, ref, source, src_msg_id, trade_day, dup_key, dup_ord, \
     version) \
     VALUES ($1, $2, $3, $4, $5, $6, CASE WHEN $7 THEN $8 END, CASE WHEN $9 THEN $10 END, \
     CASE WHEN $11 THEN $12 END, CASE WHEN $13 THEN $14 END, CASE WHEN $15 THEN $16 END, \
     CASE WHEN $17 THEN $18 END, CASE WHEN $19 THEN $20 END, CASE WHEN $21 THEN $22 END, \
     jsonb_build_object('tds_rate_bp', $23::int), \
     CASE WHEN $24 THEN make_date($25::int, $26::int, $27::int) END, $28, $29::int, \
     'T-tmp-' || txid_current()::text, $30, CASE WHEN $31 THEN $32 END, \
     make_date($33::int, $34::int, $35::int), decode($36, 'hex'), 0, 1) \
     ON CONFLICT (dup_key, dup_ord) WHERE source = 'wa' AND NOT void DO NOTHING \
     RETURNING id";

/// `T-` plus the id, zero-padded to 4 digits, as the REST `SET_REF_SQL`; returns the `ref`.
const SET_REF_SQL: &str = "UPDATE trade SET ref = 'T-' || lpad(id::text, greatest(length(id::text), 4), '0') \
     WHERE id = $1 RETURNING ref";

const AFTER_SQL: &str = "SELECT to_jsonb(t)::text FROM trade t WHERE t.id = $1";

/// A trade written by [`create_in_tx`] and its event, for the caller to append.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TxCreated {
    /// The trade as written (version 1, `reallot_state` `Pending`).
    pub trade: Trade,
    /// The `trade.create` event, built as the REST path builds it.
    pub event: NewEvent,
}

/// Creates one trade on `tx` (serial, ref, tax snapshot, dup key) without committing. A held dup
/// key is `DUPLICATE_HELD`; the caller appends `event` after its `outbox` rows.
pub async fn create_in_tx(
    tx: &mut dyn Tx,
    ctx: &WriteCtx,
    body: TradeCreate,
    idem: &dyn Idem,
    clock: &dyn Clock,
) -> Result<TxCreated, Error> {
    check(ctx, &body)?;
    let (trade_type, price_state) = resolve(&body);
    let mut body = body;
    body.trade_type = trade_type;

    let side = side_text(body.side)?;
    let pricing = pricing_text(body.pricing_type)?;
    let state = price_state_text(price_state)?;
    let source = source_text(ctx.source)?;
    let group = group_key(&body)?;
    let day = clock.today_ist();
    let dup_key = idem.dup_key(
        body.counterparty_id,
        body.commodity_id,
        body.qty.value,
        body.premium_paise,
        day,
    );

    tx.execute(
        SERIAL_LOCK_SQL,
        &[Param::I64(SERIAL_LOCK_NS), Param::I64(group)],
    )
    .await?;
    let tds = tx
        .fetch_i64(PARTY_TDS_SQL, &[Param::I64(body.counterparty_id.get())])
        .await?
        .ok_or_else(|| validation("counterparty_id", "unknown"))?;
    let base = tx
        .fetch_text(BASE_UNIT_SQL, &[Param::I64(body.commodity_id.get())])
        .await?
        .ok_or_else(|| validation("commodity_id", "unknown"))?;
    if body.qty.unit_code != base {
        return Err(validation("qty.unit_code", "base_unit"));
    }
    let serial = tx
        .fetch_i64(
            NEXT_SERIAL_SQL,
            &[
                Param::I64(body.commodity_id.get()),
                Param::Text(side.into()),
            ],
        )
        .await?
        .ok_or_else(|| internal("next serial returned no row"))?;

    let money = |m: Option<Money>| opt(m.map(Money::paise));
    let (pd_set, py, pm, pd) = date(body.promised_date);
    let (_, dy, dm, dd) = date(Some(day));
    let mut params = vec![
        Param::Text(side.into()),
        Param::Text(body.trade_type.clone().into()),
        Param::Text(pricing.into()),
        Param::I64(body.counterparty_id.get()),
        Param::I64(body.commodity_id.get()),
        Param::I64(body.qty.value.e4()),
    ];
    for (set, v) in [
        opt(body.qty_packages.map(i64::from)),
        money(body.premium_paise),
        money(body.mcx_paise),
        money(body.gst_incl_price_paise),
        opt(body.spot_usd_oz_e4),
        opt(body.spot_prem_usd_oz_e4),
        opt(body.fx_usd_inr_e4),
        money(body.duty_inr_per_unit_paise),
    ] {
        params.extend([Param::Bool(set), Param::I64(v)]);
    }
    params.extend([
        Param::I64(tds),
        Param::Bool(pd_set),
        Param::I64(py),
        Param::I64(pm),
        Param::I64(pd),
        Param::Text(state.into()),
        Param::I64(serial),
        Param::Text(source.into()),
        Param::Bool(ctx.msg_id.is_some()),
        Param::Text(ctx.msg_id.clone().unwrap_or_default().into()),
        Param::I64(dy),
        Param::I64(dm),
        Param::I64(dd),
        Param::Text(hex(&dup_key).into()),
    ]);
    let id = tx
        .fetch_i64(INSERT_SQL, &params)
        .await?
        .ok_or_else(|| Error::new(ErrorCode::DuplicateHeld, "trade dup key is held"))?;
    let r#ref = tx
        .fetch_text(SET_REF_SQL, &[Param::I64(id)])
        .await?
        .ok_or_else(|| internal("written trade not found"))?;
    let after = tx
        .fetch_text(AFTER_SQL, &[Param::I64(id)])
        .await?
        .ok_or_else(|| internal("written trade not found"))?;

    let id = TradeId::new(id);
    let mut event = NewEvent::new(
        clock.now_utc(),
        ctx.actor.clone(),
        ctx.source,
        "trade.create",
        "trade",
        id.get().to_string(),
        Version::INITIAL,
    );
    event.after = Some(after);
    event.msg_id = ctx.msg_id.clone();
    Ok(TxCreated {
        trade: Trade::new(id, r#ref, Version::INITIAL, ReallotState::Pending, body),
        event,
    })
}

/// The second advisory-lock key of the (`commodity_id`, `side`) serial group, as `lock_group`.
fn group_key(body: &TradeCreate) -> Result<i64, Error> {
    let sell = match body.side {
        Side::Sell => 1,
        _ => 0,
    };
    body.commodity_id
        .get()
        .checked_mul(2)
        .and_then(|k| k.checked_add(sell))
        .filter(|k| i32::try_from(*k).is_ok())
        .ok_or_else(|| internal("commodity id too large for the serial lock"))
}

/// A nullable `bigint` as its flag and value; the value is unused when the flag is false.
fn opt(v: Option<i64>) -> (bool, i64) {
    (v.is_some(), v.unwrap_or(0))
}

/// A nullable date as its flag and `make_date` parts; 0001-01-01 is bound when there is none.
fn date(d: Option<IstDate>) -> (bool, i64, i64, i64) {
    match d {
        Some(d) => (
            true,
            i64::from(d.year),
            i64::from(d.month),
            i64::from(d.day),
        ),
        None => (false, 1, 1, 1),
    }
}

/// Lowercase hex, for `decode($k, 'hex')`.
fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(char::from(DIGITS[usize::from(b >> 4)]));
        s.push(char::from(DIGITS[usize::from(b & 0x0f)]));
    }
    s
}

fn side_text(s: Side) -> Result<&'static str, Error> {
    match s {
        Side::Buy => Ok("buy"),
        Side::Sell => Ok("sell"),
        _ => Err(internal("unknown trade side")),
    }
}

fn pricing_text(p: PricingType) -> Result<&'static str, Error> {
    match p {
        PricingType::FixedMcx => Ok("FIXED_MCX"),
        PricingType::UnfixedMcxLater => Ok("UNFIXED_MCX_LATER"),
        PricingType::Outright => Ok("OUTRIGHT"),
        PricingType::SpotUsd => Ok("SPOT_USD"),
        _ => Err(internal("unknown pricing type")),
    }
}

fn price_state_text(p: PriceState) -> Result<&'static str, Error> {
    match p {
        PriceState::OpenUnpriced => Ok("OPEN_UNPRICED"),
        PriceState::OpenPriced => Ok("OPEN_PRICED"),
        _ => Err(internal("unknown price state")),
    }
}

fn source_text(s: Source) -> Result<&'static str, Error> {
    match s {
        Source::Wa => Ok("wa"),
        Source::Ui => Ok("ui"),
        _ => Err(validation("source", "wa_or_ui")),
    }
}

fn internal(detail: &'static str) -> Error {
    Error::new(ErrorCode::Internal, detail)
}

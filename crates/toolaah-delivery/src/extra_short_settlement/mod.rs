// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]
//! U2.56 FR-162 settlement events on a trade: the constants and the `SHORT_PRICE_DIFF` and
//! `SHORT_CARRY_FWD` builders (FR-56, FR-158, FR-159, FR-162; 04-lld/10-delta-v053-txn.md §6;
//! 11-delta-v057-data.md §4).
//!
//! Every FR-162 event has `action='extra_short_settlement'`, `object_type='trade'` and `object_id` the
//! trade id; `after.kind` is one of [`EXTRA_BILLED`], [`SHORT_CARRY_FWD`], [`SHORT_PRICE_DIFF`]. The
//! 0212 trigger re-checks the kind, the rate and the invoice keys at INSERT. The settle and carry
//! picks (`carry_settle_ask`) append these events last, at the F8 `ledger_head` slot, after the
//! `ask` and `outbox` steps (ADR-020 §6).
//!
//! `after` is hand-built JSON with integer fields only (no float, no serde). This module never emits
//! `EXTRA_BILLED`: CR-037 appends it from the FR-55 invoice line, and the kind is only named here. The
//! builders never append, lock or commit.

use toolaah_ports::{Error, ErrorCode, FieldErr, NewEvent, UtcTime, WriteCtx};
use toolaah_types::{Money, Qty, TradeId, Version};

/// `event.action` of every FR-162 settlement event (txn.md §6).
pub const ACTION: &str = "extra_short_settlement";
/// `event.object_type` of every FR-162 settlement event.
pub const OBJECT_TYPE: &str = "trade";
/// `after.kind` of the FR-55 extra billing event; CR-037 emits it, this unit never does.
pub const EXTRA_BILLED: &str = "EXTRA_BILLED";
/// `after.kind` of an FR-158 carry pick.
pub const SHORT_CARRY_FWD: &str = "SHORT_CARRY_FWD";
/// `after.kind` of an FR-159 settle pick.
pub const SHORT_PRICE_DIFF: &str = "SHORT_PRICE_DIFF";

/// The FR-159 settle event: `after = {"kind":"SHORT_PRICE_DIFF","rate_paise":<day_rate>,
/// "short_qty_e4":<pending>,"sign_rule":"<sign_rule>"}`. `day_rate` is the delivery-day (settle)
/// rate and `pending` the same short the stamp wrote. `version` is the trade version after the
/// stamp. A rate or qty <= 0, or a `sign_rule` that is not `[a-z_]+`, is `VALIDATION`.
pub fn short_price_diff_event(
    at: UtcTime,
    ctx: &WriteCtx,
    trade_id: TradeId,
    version: Version,
    day_rate: Money,
    pending: Qty,
    sign_rule: &str,
) -> Result<NewEvent, Error> {
    if day_rate.paise() <= 0 {
        return Err(invalid("rate_paise", "positive"));
    }
    if pending.e4() <= 0 {
        return Err(invalid("short_qty_e4", "positive"));
    }
    if sign_rule.is_empty()
        || !sign_rule
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b == b'_')
    {
        return Err(invalid("sign_rule", "format"));
    }
    let mut event = base(at, ctx, trade_id, version);
    event.after = Some(format!(
        "{{\"kind\":\"{SHORT_PRICE_DIFF}\",\"rate_paise\":{},\"short_qty_e4\":{},\"sign_rule\":\"{sign_rule}\"}}",
        day_rate.paise(),
        pending.e4()
    ));
    Ok(event)
}

/// The FR-158 carry event: `after = {"kind":"SHORT_CARRY_FWD","short_qty_e4":<pending>}`, with no
/// rate and no invoice keys. A qty <= 0 is `VALIDATION`.
pub fn short_carry_fwd_event(
    at: UtcTime,
    ctx: &WriteCtx,
    trade_id: TradeId,
    version: Version,
    pending: Qty,
) -> Result<NewEvent, Error> {
    if pending.e4() <= 0 {
        return Err(invalid("short_qty_e4", "positive"));
    }
    let mut event = base(at, ctx, trade_id, version);
    event.after = Some(format!(
        "{{\"kind\":\"{SHORT_CARRY_FWD}\",\"short_qty_e4\":{}}}",
        pending.e4()
    ));
    Ok(event)
}

fn base(at: UtcTime, ctx: &WriteCtx, trade_id: TradeId, version: Version) -> NewEvent {
    let mut event = NewEvent::new(
        at,
        ctx.actor.clone(),
        ctx.source,
        ACTION,
        OBJECT_TYPE,
        trade_id.get().to_string(),
        version,
    );
    event.msg_id = ctx.msg_id.clone();
    event
}

fn invalid(path: &'static str, rule: &'static str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, "FR-162 event input is invalid");
    e.fields.push(FieldErr::new(path, rule));
    e
}

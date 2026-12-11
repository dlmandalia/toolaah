//! The net FR-162 events and the stored fix answer (12-delta-v061-api.md §6; txn2 §2, §3, §4).
//! `after` is hand-built JSON with integer fields and one string, `inv_no` (no float, no serde), in
//! a fixed key order. The builders never append, lock or commit.

use toolaah_ports::{Error, ErrorCode, FieldErr, NewEvent, UtcTime, WriteCtx};
use toolaah_types::Money;

use super::seam::{Fix, NetMember};
use crate::extra_short_settlement::{ACTION, EXTRA_BILLED, OBJECT_TYPE, SHORT_CARRY_FWD};

/// `inv_no` of a net with no invoice link at event time (m6).
pub const NO_INVOICE: &str = "-";

/// The `after` keys every net event of one net shares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetEventKeys<'a> {
    pub net_id: i64,
    /// Frozen at the event: the billed or linked invoice number, or [`NO_INVOICE`].
    pub inv_no: &'a str,
    /// `petis_combined`: the net's `petis`.
    pub petis: i64,
    /// The net's original `net_e4`.
    pub net_e4: i64,
}

/// The net `EXTRA_BILLED` event of one member: `after = {"kind":"EXTRA_BILLED","net_id":..,
/// "inv_no":"..","petis_combined":..,"net_e4":..,"rate_paise":<fix_rate_p>,"fix_p":<fix_rate_p>}`.
/// A rate or `net_e4` <= 0 is `VALIDATION`.
pub fn net_extra_billed_event(
    at: UtcTime,
    ctx: &WriteCtx,
    member: NetMember,
    keys: &NetEventKeys<'_>,
    fix_rate: Money,
) -> Result<NewEvent, Error> {
    if fix_rate.paise() <= 0 {
        return Err(invalid("rate_paise", "positive"));
    }
    if keys.net_e4 <= 0 {
        return Err(invalid("net_e4", "positive"));
    }
    let mut event = base(at, ctx, member);
    event.after = Some(format!(
        "{{\"kind\":\"{EXTRA_BILLED}\",\"net_id\":{},\"inv_no\":{},\"petis_combined\":{},\"net_e4\":{},\"rate_paise\":{rate},\"fix_p\":{rate}}}",
        keys.net_id,
        json_str(keys.inv_no),
        keys.petis,
        keys.net_e4,
        rate = fix_rate.paise()
    ));
    Ok(event)
}

/// The net `SHORT_CARRY_FWD` event of one member: `after = {"kind":"SHORT_CARRY_FWD","net_id":..,
/// "inv_no":"..","petis_combined":..,"net_e4":<original>,"net_short_e4":<p_rem>}`, with no rate
/// keys. `net_short_e4` <= 0 is `VALIDATION`.
pub fn net_short_carry_fwd_event(
    at: UtcTime,
    ctx: &WriteCtx,
    member: NetMember,
    keys: &NetEventKeys<'_>,
    net_short_e4: i64,
) -> Result<NewEvent, Error> {
    if net_short_e4 <= 0 {
        return Err(invalid("net_short_e4", "positive"));
    }
    let mut event = base(at, ctx, member);
    event.after = Some(format!(
        "{{\"kind\":\"{SHORT_CARRY_FWD}\",\"net_id\":{},\"inv_no\":{},\"petis_combined\":{},\"net_e4\":{},\"net_short_e4\":{net_short_e4}}}",
        keys.net_id,
        json_str(keys.inv_no),
        keys.petis,
        keys.net_e4
    ));
    Ok(event)
}

/// The fix as stored on the `net_fix` ask: `{"fix_mcx_p":..,"fix_prem_p":..,"fix_rate_p":..}`.
/// The keys mirror the `delivery_net` columns, so the link wake copies them into its net CAS.
pub fn fix_answer_json(fix: Fix) -> String {
    format!(
        "{{\"fix_mcx_p\":{},\"fix_prem_p\":{},\"fix_rate_p\":{}}}",
        fix.0.paise(),
        fix.1.paise(),
        fix.2.paise()
    )
}

/// Reads a stored fix answer (the link wake's reader, txn2 §3): an object with exactly the three
/// integer keys in any order, any JSON whitespace (jsonb prints `", "` and `": "`), and
/// `fix_rate_p = fix_mcx_p + fix_prem_p`. Anything else is `None`.
pub fn parse_fix_answer_json(text: &str) -> Option<Fix> {
    let body = text.trim().strip_prefix('{')?.strip_suffix('}')?.trim();
    let (mut mcx, mut prem, mut rate) = (None, None, None);
    for pair in body.split(',') {
        let (key, value) = pair.split_once(':')?;
        let slot = match key.trim() {
            "\"fix_mcx_p\"" => &mut mcx,
            "\"fix_prem_p\"" => &mut prem,
            "\"fix_rate_p\"" => &mut rate,
            _ => return None,
        };
        if slot.is_some() {
            return None;
        }
        *slot = Some(int(value.trim())?);
    }
    let (mcx, prem, rate) = (mcx?, prem?, rate?);
    if mcx.checked_add(prem)? != rate {
        return None;
    }
    Some((
        Money::from_paise(mcx),
        Money::from_paise(prem),
        Money::from_paise(rate),
    ))
}

/// An optional `-` and 1 to 18 ASCII digits.
fn int(s: &str) -> Option<i64> {
    let digits = s.strip_prefix('-').unwrap_or(s);
    if digits.is_empty() || digits.len() > 18 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// `s` as a JSON string literal: `"` and `\` escaped, control characters as `\u00XX`.
fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn base(at: UtcTime, ctx: &WriteCtx, member: NetMember) -> NewEvent {
    let mut event = NewEvent::new(
        at,
        ctx.actor.clone(),
        ctx.source,
        ACTION,
        OBJECT_TYPE,
        member.trade_id.get().to_string(),
        member.version,
    );
    event.msg_id = ctx.msg_id.clone();
    event
}

fn invalid(path: &'static str, rule: &'static str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, "FR-162 net event input is invalid");
    e.fields.push(FieldErr::new(path, rule));
    e
}

//! U2.41 M04 outbound settings: the global send gate, payable wording, product list, LKS JID
//! allowlist and `outbox.trading_day_end` as typed reads and writes over the `Settings` port
//! (FR-133, FR-134, FR-135; AT-FR-133-a, AT-FR-134-a, AT-FR-135-a; 04-lld/06-delta-v032-data.md §3;
//! ADR-021).
//!
//! Every read is one `Settings::get`; nothing is cached. Every write validates first and is then one
//! `Settings::set` with the caller's `WriteCtx` and `expected` version, so it adds one `ver` row and
//! one FR-2 event. `gate_version` and `allowlist_version` are that row `ver` (ADR-024).
//!
//! Errors: a missing key reads as its default; invalid input or a stored value of the wrong shape is
//! `VALIDATION` with a `FieldErr` on the key, and no write; any other port error is passed on
//! unchanged. The gate fails closed (ADR-021 V13): any stored value other than
//! `{"state":"OPEN", ..}` reads as CLOSED, but a failed read is an `Err`, never OPEN.
//!
//! Who may write (admin / Dipen) and the `/v1/settings` routes are U2.45.
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing
)]
#![allow(clippy::result_large_err)]

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use toolaah_ports::{Error, ErrorCode, FieldErr, Settings, WriteCtx};
use toolaah_types::Version;

/// Global send gate, `{"state":"OPEN"|"CLOSED","approval_text"?}` (FR-133; ADR-021).
pub const OUTBOUND_GATE_KEY: &str = "outbound_gate";
/// Payable line template, a JSON string (AT-FR-131-a; 04-lld/06-delta-v032-data.md §3).
pub const PAYABLE_WORDING_KEY: &str = "payable_wording";
/// Product list, a JSON array of `{"name","unit","peti"}` (FR-134).
pub const PRODUCT_LIST_KEY: &str = "product_list";
/// LKS group JIDs the handoff may send to, a JSON array of strings (ADR-021).
pub const LKS_ALLOWLIST_KEY: &str = "lks_jid_allowlist";
/// End of the trading day, a JSON string `"HH:MM"`, always IST (FR-135).
pub const TRADING_DAY_END_KEY: &str = "outbox.trading_day_end";

/// Gate state when the key is missing: CLOSED (FR-133; ADR-021 V13).
pub const DEFAULT_GATE: Gate = Gate {
    state: GateState::Closed,
    gate_version: None,
};
/// Payable wording when the key is missing (AT-FR-131-a).
pub const DEFAULT_PAYABLE_WORDING: &str =
    "*RTGS PAYABLE AFTER TDS(<rate>) = APPROXIMATELY ₹<amount>*";
/// Trading-day end when the key is missing, IST (FR-135).
pub const DEFAULT_TRADING_DAY_END: &str = "00:00";

/// Global send gate state (FR-133; ADR-021).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GateState {
    /// Sends may be handed off.
    Open,
    /// Sends are held (HELD_GATED).
    Closed,
}

/// The gate as read, with the row `ver` as `gate_version` (`None` when the key is missing).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gate {
    pub state: GateState,
    pub gate_version: Option<Version>,
}

/// One product line (FR-134).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Product {
    pub name: String,
    pub unit: String,
    pub peti: bool,
}

/// The LKS JID allowlist as read, with the row `ver` as `allowlist_version` (`None` when missing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allowlist {
    pub jids: Vec<String>,
    pub allowlist_version: Option<Version>,
}

/// End of the trading day in IST, 00:00-23:59 (FR-135).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TradingDayEnd {
    pub hour: u8,
    pub minute: u8,
}

impl TradingDayEnd {
    /// Parses exactly `HH:MM`, hour 00-23 and minute 00-59, with no space or zone (FR-135).
    pub fn parse(text: &str) -> Result<TradingDayEnd, Error> {
        let bad = || {
            invalid(
                TRADING_DAY_END_KEY,
                "hhmm_00_00_23_59",
                "must be HH:MM, 00:00-23:59 IST",
            )
        };
        let &[h1, h2, b':', m1, m2] = text.as_bytes() else {
            return Err(bad());
        };
        let digit = |b: u8| b.is_ascii_digit().then(|| b - b'0');
        match (digit(h1), digit(h2), digit(m1), digit(m2)) {
            (Some(h1), Some(h2), Some(m1), Some(m2)) => {
                let hour = h1 * 10 + h2;
                let minute = m1 * 10 + m2;
                if hour > 23 || minute > 59 {
                    return Err(bad());
                }
                Ok(TradingDayEnd { hour, minute })
            }
            _ => Err(bad()),
        }
    }
}

#[derive(Serialize)]
struct GateValue<'a> {
    state: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    approval_text: Option<&'a str>,
}

/// Reads the gate: OPEN only for a stored `{"state":"OPEN", ..}` (FR-133; AT-FR-133-a; ADR-021 V13).
pub fn read_gate(settings: &dyn Settings) -> Result<Gate, Error> {
    match settings.get(OUTBOUND_GATE_KEY) {
        Ok(setting) => {
            // A JSON object only: serde would also read a derived struct from an array.
            let open = serde_json::from_str::<serde_json::Value>(&setting.value)
                .is_ok_and(|v| v.as_object().and_then(|o| o.get("state")) == Some(&"OPEN".into()));
            Ok(Gate {
                state: if open {
                    GateState::Open
                } else {
                    GateState::Closed
                },
                gate_version: Some(setting.version),
            })
        }
        Err(e) if e.code == ErrorCode::NotFound => Ok(DEFAULT_GATE),
        Err(e) => Err(e),
    }
}

/// Opens the gate; blank approval text is refused with no write. Stores the trimmed text so it
/// reaches the FR-2 event (ADR-021). Returns the new `gate_version`.
pub async fn open_gate(
    settings: &dyn Settings,
    ctx: &WriteCtx,
    expected: Version,
    approval_text: &str,
) -> Result<Version, Error> {
    let text = approval_text.trim();
    if text.is_empty() {
        return Err(invalid(
            OUTBOUND_GATE_KEY,
            "approval_text_required",
            "opening needs approval text",
        ));
    }
    let value = to_json(
        OUTBOUND_GATE_KEY,
        &GateValue {
            state: "OPEN",
            approval_text: Some(text),
        },
    )?;
    write(settings, ctx, OUTBOUND_GATE_KEY, expected, value).await
}

/// Closes the gate. Returns the new `gate_version` (FR-133; ADR-021).
pub async fn close_gate(
    settings: &dyn Settings,
    ctx: &WriteCtx,
    expected: Version,
) -> Result<Version, Error> {
    let value = to_json(
        OUTBOUND_GATE_KEY,
        &GateValue {
            state: "CLOSED",
            approval_text: None,
        },
    )?;
    write(settings, ctx, OUTBOUND_GATE_KEY, expected, value).await
}

/// The stored payable wording, or `DEFAULT_PAYABLE_WORDING` when missing (AT-FR-131-a).
pub fn read_payable_wording(settings: &dyn Settings) -> Result<String, Error> {
    read_or(settings, PAYABLE_WORDING_KEY, "json_string", || {
        DEFAULT_PAYABLE_WORDING.to_owned()
    })
}

/// Stores the payable wording; blank text is refused with no write (AT-FR-131-a).
pub async fn set_payable_wording(
    settings: &dyn Settings,
    ctx: &WriteCtx,
    expected: Version,
    text: &str,
) -> Result<Version, Error> {
    if text.trim().is_empty() {
        return Err(invalid(
            PAYABLE_WORDING_KEY,
            "non_blank",
            "must not be blank",
        ));
    }
    let value = to_json(PAYABLE_WORDING_KEY, &text)?;
    write(settings, ctx, PAYABLE_WORDING_KEY, expected, value).await
}

/// Silver (KG, peti) and Gold (10 GM, no peti) (FR-134; ADR-024).
pub fn default_products() -> Vec<Product> {
    vec![
        Product {
            name: "Silver".to_owned(),
            unit: "KG".to_owned(),
            peti: true,
        },
        Product {
            name: "Gold".to_owned(),
            unit: "10 GM".to_owned(),
            peti: false,
        },
    ]
}

/// The product list, or `default_products()` when missing (FR-134; AT-FR-134-a).
pub fn read_products(settings: &dyn Settings) -> Result<Vec<Product>, Error> {
    let rule = "product_array";
    let rows: Vec<serde_json::Map<String, serde_json::Value>> = match settings.get(PRODUCT_LIST_KEY)
    {
        Ok(setting) => parse(PRODUCT_LIST_KEY, rule, &setting.value)?,
        Err(e) if e.code == ErrorCode::NotFound => return Ok(default_products()),
        Err(e) => return Err(e),
    };
    // Each item must be an object: serde would also read a derived struct from an array.
    rows.into_iter()
        .map(|row| {
            serde_json::from_value(serde_json::Value::Object(row))
                .map_err(|_| invalid(PRODUCT_LIST_KEY, rule, "stored value has the wrong shape"))
        })
        .collect()
}

/// Whether `name` is in the list, trimmed and case-insensitive (FR-134; AT-FR-134-a).
pub fn has_product(settings: &dyn Settings, name: &str) -> Result<bool, Error> {
    let want = fold(name);
    Ok(read_products(settings)?
        .iter()
        .any(|p| fold(&p.name) == want))
}

/// Replaces the whole list. Refuses a blank name or unit, or two names equal after trim and
/// case-fold; an empty list is allowed (FR-134).
pub async fn set_products(
    settings: &dyn Settings,
    ctx: &WriteCtx,
    expected: Version,
    list: &[Product],
) -> Result<Version, Error> {
    let mut seen = HashSet::new();
    for p in list {
        if p.name.trim().is_empty() || p.unit.trim().is_empty() {
            return Err(invalid(
                PRODUCT_LIST_KEY,
                "non_blank",
                "product name and unit must not be blank",
            ));
        }
        if !seen.insert(fold(&p.name)) {
            return Err(invalid(
                PRODUCT_LIST_KEY,
                "unique_name",
                "product names must be unique",
            ));
        }
    }
    let value = to_json(PRODUCT_LIST_KEY, &list)?;
    write(settings, ctx, PRODUCT_LIST_KEY, expected, value).await
}

/// The LKS JID allowlist and its `allowlist_version`; empty and `None` when missing (ADR-021).
pub fn read_allowlist(settings: &dyn Settings) -> Result<Allowlist, Error> {
    match settings.get(LKS_ALLOWLIST_KEY) {
        Ok(setting) => Ok(Allowlist {
            jids: parse(LKS_ALLOWLIST_KEY, "string_array", &setting.value)?,
            allowlist_version: Some(setting.version),
        }),
        Err(e) if e.code == ErrorCode::NotFound => Ok(Allowlist {
            jids: Vec::new(),
            allowlist_version: None,
        }),
        Err(e) => Err(e),
    }
}

/// Replaces the allowlist; a blank JID is refused with no write. Returns the new
/// `allowlist_version` (ADR-021).
pub async fn set_allowlist(
    settings: &dyn Settings,
    ctx: &WriteCtx,
    expected: Version,
    jids: &[String],
) -> Result<Version, Error> {
    if jids.iter().any(|j| j.trim().is_empty()) {
        return Err(invalid(
            LKS_ALLOWLIST_KEY,
            "non_blank",
            "a JID must not be blank",
        ));
    }
    let value = to_json(LKS_ALLOWLIST_KEY, &jids)?;
    write(settings, ctx, LKS_ALLOWLIST_KEY, expected, value).await
}

/// Reads `outbox.trading_day_end` on every call; `00:00` when missing, `VALIDATION` when the stored
/// value is not a valid `"HH:MM"` (FR-135; AT-FR-135-a).
pub fn read_trading_day_end(settings: &dyn Settings) -> Result<TradingDayEnd, Error> {
    let text = read_or(settings, TRADING_DAY_END_KEY, "hhmm_00_00_23_59", || {
        DEFAULT_TRADING_DAY_END.to_owned()
    })?;
    TradingDayEnd::parse(&text)
}

/// Stores `outbox.trading_day_end` after the `TradingDayEnd::parse` check (FR-135).
pub async fn set_trading_day_end(
    settings: &dyn Settings,
    ctx: &WriteCtx,
    expected: Version,
    hhmm: &str,
) -> Result<Version, Error> {
    TradingDayEnd::parse(hhmm)?;
    let value = to_json(TRADING_DAY_END_KEY, &hhmm)?;
    write(settings, ctx, TRADING_DAY_END_KEY, expected, value).await
}

/// One `Settings::set`; port errors (including `VERSION_STALE`) come back unchanged.
async fn write(
    settings: &dyn Settings,
    ctx: &WriteCtx,
    key: &str,
    expected: Version,
    value: String,
) -> Result<Version, Error> {
    Ok(settings.set(ctx, key, expected, value).await?.version)
}

/// The stored value parsed as `T`, or `default()` when the key is missing.
fn read_or<T: for<'de> Deserialize<'de>>(
    settings: &dyn Settings,
    key: &'static str,
    rule: &'static str,
    default: impl FnOnce() -> T,
) -> Result<T, Error> {
    match settings.get(key) {
        Ok(setting) => parse(key, rule, &setting.value),
        Err(e) if e.code == ErrorCode::NotFound => Ok(default()),
        Err(e) => Err(e),
    }
}

fn parse<T: for<'de> Deserialize<'de>>(
    key: &'static str,
    rule: &'static str,
    value: &str,
) -> Result<T, Error> {
    serde_json::from_str(value).map_err(|_| invalid(key, rule, "stored value has the wrong shape"))
}

fn to_json<T: Serialize + ?Sized>(key: &'static str, value: &T) -> Result<String, Error> {
    serde_json::to_string(value)
        .map_err(|e| Error::new(ErrorCode::Internal, format!("{key}: encode: {e}")))
}

fn fold(name: &str) -> String {
    name.trim().to_lowercase()
}

fn invalid(key: &'static str, rule: &'static str, why: &str) -> Error {
    let mut e = Error::new(ErrorCode::Validation, format!("{key} {why}"));
    e.fields.push(FieldErr::new(key, rule));
    e
}

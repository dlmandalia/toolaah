//! The fixed check array and the pure `evaluate` (FR-89..91; 04-lld/01-budgets-core.md M16).

use std::borrow::Cow;

use toolaah_ports::{DoCreate, DoWarning, Error, ErrorCode, FieldErr};
use toolaah_types::BarId;

use super::{DoFacts, TradeFacts};

/// Rule 1: trades do not share one issuer (FR-91).
pub const MIXED_ISSUER: &str = "mixed_issuer";
/// Rule 2: trades do not share one counterparty (FR-91).
pub const MIXED_COUNTERPARTY: &str = "mixed_counterparty";
/// Rule 3: trades do not share one logistics firm (FR-91).
pub const MIXED_LOGISTICS: &str = "mixed_logistics";
/// Rule 4: a trade's price is not fixed (FR-90).
pub const PRICE_UNFIXED: &str = "price_unfixed";
/// Rule 5: no allotment, or it has no bars (FR-89).
pub const NO_ALLOTMENT: &str = "no_allotment";
/// Rule 6: no linked invoice, or its number is blank (FR-89, FR-90).
pub const INVOICE_UNLINKED: &str = "invoice_unlinked";
/// Rule 7: invoice bars are not the allotted bars (FR-89, FR-90).
pub const INVOICE_BARS_MISMATCH: &str = "invoice_bars_mismatch";
/// Rule 8: invoice weight total differs from the allotment's (FR-90; CR-087).
pub const INVOICE_TOTALS_MISMATCH: &str = "invoice_totals_mismatch";
/// Rule 9: no authority letter, no presented collector, or their names or last 4 differ (FR-90).
pub const COLLECTOR_MISMATCH: &str = "collector_mismatch";
/// Non-blocking warning: invoice net and allotted amount differ by more than
/// [`INVOICE_AMOUNT_WARN_PAISE`] (CR-087).
pub const INVOICE_AMOUNT_MISMATCH: &str = "invoice_amount_mismatch";
/// Non-blocking warning: an allotted trade has no rate, so the amount is not checked; no rate is
/// invented and no partial sum is used (CR-107).
pub const RATE_MISSING: &str = "rate_missing";
/// A difference above this many paise warns; exactly this many does not (CR-087).
pub const INVOICE_AMOUNT_WARN_PAISE: u64 = 100;

/// The facts with `trades` in request order, so an index is an index into `trade_ids`.
struct Ordered<'a> {
    trades: Vec<&'a TradeFacts>,
    facts: &'a DoFacts,
}

/// A check: `Err` holds the failing field path.
type Check = fn(&Ordered<'_>) -> Result<(), Cow<'static, str>>;

/// Every check, run in this order; the first failure wins.
const CHECKS: [(&str, Check); 9] = [
    (MIXED_ISSUER, mixed_issuer),
    (MIXED_COUNTERPARTY, mixed_counterparty),
    (MIXED_LOGISTICS, mixed_logistics),
    (PRICE_UNFIXED, price_unfixed),
    (NO_ALLOTMENT, no_allotment),
    (INVOICE_UNLINKED, invoice_unlinked),
    (INVOICE_BARS_MISMATCH, invoice_bars_mismatch),
    (INVOICE_TOTALS_MISMATCH, invoice_totals_mismatch),
    (COLLECTOR_MISMATCH, collector_mismatch),
];

/// Runs the DO checks on `facts` for `body`; pure and sync. `VALIDATION` for a bad request,
/// `NOT_FOUND` for a trade the facts lack, `INTERNAL` for a malformed facts set, and `BLOCKED_DO`
/// with one field on the first failing check. When every check passes, `Some` carries the
/// non-blocking [`INVOICE_AMOUNT_MISMATCH`] or [`RATE_MISSING`] warning.
pub fn evaluate(body: &DoCreate, facts: &DoFacts) -> Result<Option<DoWarning>, Error> {
    validate(body)?;
    let ordered = Ordered {
        trades: cover(body, facts)?,
        facts,
    };
    for (rule, check) in CHECKS {
        if let Err(path) = check(&ordered) {
            return Err(with_field(
                ErrorCode::BlockedDo,
                "DO check failed",
                path,
                rule,
            ));
        }
    }
    Ok(amount_warning(facts))
}

/// [`RATE_MISSING`] when the allotted amount is unknown (CR-107); otherwise the warning when it
/// differs from the invoice net by more than [`INVOICE_AMOUNT_WARN_PAISE`].
fn amount_warning(facts: &DoFacts) -> Option<DoWarning> {
    let allotment = facts.allotment.as_ref()?;
    let net = facts.invoice.as_ref()?.totals.amount;
    let Some(allotted) = allotment.amount else {
        return Some(DoWarning::without_allotted(RATE_MISSING, net));
    };
    (net.paise().abs_diff(allotted.paise()) > INVOICE_AMOUNT_WARN_PAISE)
        .then(|| DoWarning::new(INVOICE_AMOUNT_MISMATCH, net, allotted))
}

/// Request validation, before any lookup: at least one trade id, none repeated.
pub(super) fn validate(body: &DoCreate) -> Result<(), Error> {
    if body.trade_ids.is_empty() {
        return Err(with_field(
            ErrorCode::Validation,
            "trade_ids is empty",
            "trade_ids",
            "min_items",
        ));
    }
    for (i, id) in body.trade_ids.iter().enumerate() {
        if body.trade_ids.iter().take(i).any(|seen| seen == id) {
            return Err(with_field(
                ErrorCode::Validation,
                "trade_ids repeats a trade",
                format!("trade_ids[{i}]"),
                "duplicate",
            ));
        }
    }
    Ok(())
}

/// Matches each requested trade id to exactly one `TradeFacts`, in request order.
fn cover<'a>(body: &DoCreate, facts: &'a DoFacts) -> Result<Vec<&'a TradeFacts>, Error> {
    let mut ordered = Vec::with_capacity(body.trade_ids.len());
    for (i, id) in body.trade_ids.iter().enumerate() {
        let mut found = facts.trades.iter().filter(|t| t.trade_id == *id);
        match (found.next(), found.next()) {
            (Some(t), None) => ordered.push(t),
            (None, _) => {
                return Err(with_field(
                    ErrorCode::NotFound,
                    "trade not found",
                    format!("trade_ids[{i}]"),
                    "not_found",
                ));
            }
            (Some(_), Some(_)) => return Err(malformed()),
        }
    }
    // Each requested id matched once and ids are unique, so any surplus is a trade not asked for.
    if facts.trades.len() != ordered.len() {
        return Err(malformed());
    }
    Ok(ordered)
}

fn malformed() -> Error {
    Error::new(
        ErrorCode::Internal,
        "DO facts lookup returned a malformed result",
    )
}

fn with_field(
    code: ErrorCode,
    detail: &'static str,
    path: impl Into<Cow<'static, str>>,
    rule: &'static str,
) -> Error {
    let mut err = Error::new(code, detail);
    err.fields.push(FieldErr::new(path, rule));
    err
}

/// Index of the first trade whose `key` differs from the first trade's.
fn first_differing<K: PartialEq>(
    trades: &[&TradeFacts],
    key: fn(&TradeFacts) -> K,
) -> Option<usize> {
    let first = trades.first().map(|t| key(t));
    trades.iter().position(|t| Some(key(t)) != first)
}

fn at_index(i: Option<usize>) -> Result<(), Cow<'static, str>> {
    match i {
        None => Ok(()),
        Some(i) => Err(format!("trade_ids[{i}]").into()),
    }
}

fn pass_or(ok: bool, path: &'static str) -> Result<(), Cow<'static, str>> {
    if ok { Ok(()) } else { Err(path.into()) }
}

fn mixed_issuer(o: &Ordered<'_>) -> Result<(), Cow<'static, str>> {
    at_index(first_differing(&o.trades, |t| t.issuer_id))
}

fn mixed_counterparty(o: &Ordered<'_>) -> Result<(), Cow<'static, str>> {
    at_index(first_differing(&o.trades, |t| t.counterparty_id))
}

fn mixed_logistics(o: &Ordered<'_>) -> Result<(), Cow<'static, str>> {
    at_index(first_differing(&o.trades, |t| t.logistics_firm))
}

fn price_unfixed(o: &Ordered<'_>) -> Result<(), Cow<'static, str>> {
    at_index(o.trades.iter().position(|t| !t.price_fixed))
}

fn no_allotment(o: &Ordered<'_>) -> Result<(), Cow<'static, str>> {
    let ok = o
        .facts
        .allotment
        .as_ref()
        .is_some_and(|a| !a.bars.is_empty());
    pass_or(ok, "trade_ids")
}

fn invoice_unlinked(o: &Ordered<'_>) -> Result<(), Cow<'static, str>> {
    let ok = o
        .facts
        .invoice
        .as_ref()
        .is_some_and(|inv| !inv.invoice_no.trim().is_empty());
    pass_or(ok, "invoice_no")
}

// Rules 7 and 8 run after 5 and 6, so both sides are present; a missing side still blocks.
fn invoice_bars_mismatch(o: &Ordered<'_>) -> Result<(), Cow<'static, str>> {
    let ok = o
        .facts
        .allotment
        .as_ref()
        .zip(o.facts.invoice.as_ref())
        .is_some_and(|(a, inv)| same_bars(&a.bars, &inv.bars));
    pass_or(ok, "invoice.bars")
}

fn invoice_totals_mismatch(o: &Ordered<'_>) -> Result<(), Cow<'static, str>> {
    let ok = o
        .facts
        .allotment
        .as_ref()
        .zip(o.facts.invoice.as_ref())
        .is_some_and(|(a, inv)| a.qty == inv.totals.qty);
    pass_or(ok, "invoice.totals")
}

// Both sides must be present; an ID with no letter is not authority (CR-086, ADR-026).
fn collector_mismatch(o: &Ordered<'_>) -> Result<(), Cow<'static, str>> {
    let f = o.facts;
    let ok = f
        .expected_collector
        .as_ref()
        .zip(f.presented_collector.as_ref())
        .is_some_and(|(letter, presented)| {
            normalised(&letter.collector_name) == normalised(&presented.name)
                && letter.aadhaar_last4 == presented.aadhaar_last4
        });
    pass_or(ok, "collector")
}

/// Trimmed, each run of Unicode whitespace collapsed to one space, then lowercased.
fn normalised(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Same multiset of bar ids, order ignored.
fn same_bars(a: &[BarId], b: &[BarId]) -> bool {
    let (mut a, mut b) = (a.to_vec(), b.to_vec());
    a.sort_unstable();
    b.sort_unstable();
    a == b
}

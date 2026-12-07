//! `PgDoFactsLookup`: the read-only DO check facts over trade, allocation, bar and the linked
//! invoice with its `invoice_bar` rows (CR-082). The allotment carries its weight total and the
//! allotted amount: per trade, the live allotted weight in e4 x (`premium_paise` + `mcx_paise`),
//! rounded half-up to paise as `(w_e4 x rate + 5000) / 10000`, summed over the trades; `None` when
//! a trade with allotted bars has no premium or no MCX (CR-087). The invoice carries
//! `payload.net_paise`.
//!
//! [`read`] holds the one copy of every facts query, on one connection: the preview runs it on a
//! pool connection, pack on its txn after the trade lock (CR-094).

use std::collections::BTreeMap;

use sqlx::{PgConnection, PgPool};
use toolaah_ports::{Error, ErrorCode};
use toolaah_types::{BarId, IssuerId, Money, PartyId, Qty, TradeId, VaultId};

use super::error::{ambiguous, map};
use super::link::{self, Link};
use crate::checks::{
    Allotment, DoFacts, DoFactsLookup, LinkedInvoice, LogisticsFirmId, Totals, TradeFacts,
};

/// Issuer of every trade: main has no trade-to-issuer column (defects.md (b)).
pub const TRADE_ISSUER_SENTINEL: IssuerId = IssuerId::new(0);
/// Logistics firm of every trade: main has no logistics-firm column (defects.md (b)).
pub const LOGISTICS_FIRM_SENTINEL: LogisticsFirmId = LogisticsFirmId::new(0);

/// Stands in for an invoice bar with no single exact allotted match; never an allotted bar id, so
/// rule 7 blocks (defects.md CR-082 (e)).
const UNMATCHED_BAR: BarId = BarId::new(0);

/// An allotted bar: id, weight at 1e-4, `bar_no`.
type AllottedBar = (i64, i64, Option<String>);

/// A live allotted bar's trade, the trade's `premium_paise` and `mcx_paise`, and the bar weight at
/// 1e-4.
type RatedBar = (i64, Option<i64>, Option<i64>, i64);

/// `DoFactsLookup` over Postgres; read-only, no row locks.
pub struct PgDoFactsLookup {
    pool: PgPool,
}

impl PgDoFactsLookup {
    /// A lookup over `pool`.
    pub fn new(pool: PgPool) -> PgDoFactsLookup {
        PgDoFactsLookup { pool }
    }
}

impl DoFactsLookup for PgDoFactsLookup {
    async fn facts(&self, trade_ids: &[TradeId], _vault_id: VaultId) -> Result<DoFacts, Error> {
        let mut conn = self.pool.acquire().await.map_err(map)?;
        read(&mut conn, trade_ids).await
    }
}

/// The DO check facts for `trade_ids` on `conn` (a pool connection or the pack txn). Plain
/// `SELECT`s only: no row locks.
pub(super) async fn read(conn: &mut PgConnection, trade_ids: &[TradeId]) -> Result<DoFacts, Error> {
    let ids: Vec<i64> = trade_ids.iter().map(|t| t.get()).collect();
    let rows: Vec<(i64, bool, i64)> = sqlx::query_as(
        "SELECT id, price_state = 'OPEN_PRICED', counterparty_id FROM trade \
         WHERE id = ANY($1) AND NOT void ORDER BY id",
    )
    .bind(ids.as_slice())
    .fetch_all(&mut *conn)
    .await
    .map_err(map)?;
    let trades = rows
        .into_iter()
        .map(|(id, fixed, party)| {
            TradeFacts::new(
                TradeId::new(id),
                fixed,
                TRADE_ISSUER_SENTINEL,
                PartyId::new(party),
                LOGISTICS_FIRM_SENTINEL,
            )
        })
        .collect();
    let bars: Vec<AllottedBar> = sqlx::query_as(
        "SELECT b.id, b.weight, b.bar_no FROM allocation a JOIN bar b ON b.id = a.bar_id \
         WHERE a.trade_id = ANY($1) AND a.state <> 'REVERSED' ORDER BY b.id",
    )
    .bind(ids.as_slice())
    .fetch_all(&mut *conn)
    .await
    .map_err(map)?;
    let allotment = if bars.is_empty() {
        None
    } else {
        let mut qty = Qty::from_e4(0);
        for (_, weight, _) in &bars {
            qty = qty
                .checked_add(Qty::from_e4(*weight))
                .map_err(|_| Error::new(ErrorCode::Internal, "allotted weight overflow"))?;
        }
        let bar_ids = bars.iter().map(|(id, _, _)| BarId::new(*id)).collect();
        let rated: Vec<RatedBar> = sqlx::query_as(
            "SELECT a.trade_id, t.premium_paise, t.mcx_paise, b.weight FROM allocation a \
             JOIN bar b ON b.id = a.bar_id JOIN trade t ON t.id = a.trade_id \
             WHERE a.trade_id = ANY($1) AND a.state <> 'REVERSED'",
        )
        .bind(ids.as_slice())
        .fetch_all(&mut *conn)
        .await
        .map_err(map)?;
        Some(Allotment::new(bar_ids, qty, allotted_amount(&rated)?))
    };
    let invoice = match link::resolve(&mut *conn, &link::distinct_ids(trade_ids)).await? {
        Link::Unlinked => None,
        Link::Ambiguous => return Err(ambiguous()),
        Link::Linked(id) => Some(linked(conn, id, &bars).await?),
    };
    // The collector facts are the request's; `set_request_collectors` sets them (CR-086).
    Ok(DoFacts::new(trades, allotment, invoice, None, None))
}

/// The linked invoice: its number, its `invoice_bar` rows mapped to allotted bars, the sum of
/// their weights and `payload.net_paise`.
async fn linked(
    conn: &mut PgConnection,
    id: i64,
    allotted: &[AllottedBar],
) -> Result<LinkedInvoice, Error> {
    let (invoice_no, net): (String, Option<String>) =
        sqlx::query_as("SELECT invoice_no, payload ->> 'net_paise' FROM invoice WHERE id = $1")
            .bind(id)
            .fetch_one(&mut *conn)
            .await
            .map_err(map)?;
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT bar_no, weight_e4 FROM invoice_bar WHERE invoice_id = $1 ORDER BY bar_no",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await
    .map_err(map)?;
    let mut qty = Qty::from_e4(0);
    for (_, weight) in &rows {
        qty = qty
            .checked_add(Qty::from_e4(*weight))
            .map_err(|_| Error::new(ErrorCode::Internal, "invoice bar weight overflow"))?;
    }
    let amount = net
        .and_then(|n| n.parse::<i64>().ok())
        .map(Money::from_paise)
        .ok_or_else(|| {
            Error::new(
                ErrorCode::Internal,
                "invoice payload net_paise is not an integer",
            )
        })?;
    Ok(LinkedInvoice::new(
        invoice_no,
        match_bars(&rows, allotted),
        Totals::new(qty, amount),
    ))
}

/// The allotted amount: per trade, `(sum of weight_e4 x (premium + mcx) + 5000) / 10000` (half-up
/// to paise, the formula of toolaah-docs `net_extra_amount_paise`), summed. `None` when any trade
/// lacks a rate; `INTERNAL` when the result does not fit `i64`.
fn allotted_amount(rows: &[RatedBar]) -> Result<Option<Money>, Error> {
    let overflow = || Error::new(ErrorCode::Internal, "allotted amount overflow");
    let mut trades: BTreeMap<i64, (i128, Option<i64>, Option<i64>)> = BTreeMap::new();
    for (trade, premium, mcx, weight) in rows {
        let entry = trades.entry(*trade).or_insert((0, *premium, *mcx));
        entry.0 = entry
            .0
            .checked_add(i128::from(*weight))
            .ok_or_else(overflow)?;
    }
    let mut total: i128 = 0;
    for (weight, premium, mcx) in trades.into_values() {
        let (Some(premium), Some(mcx)) = (premium, mcx) else {
            return Ok(None);
        };
        let amount = i128::from(premium)
            .checked_add(i128::from(mcx))
            .and_then(|rate| weight.checked_mul(rate))
            .and_then(|p| p.checked_add(5_000))
            .and_then(|p| p.checked_div(10_000))
            .ok_or_else(overflow)?;
        total = total.checked_add(amount).ok_or_else(overflow)?;
    }
    i64::try_from(total)
        .map(|p| Some(Money::from_paise(p)))
        .map_err(|_| overflow())
}

/// One `BarId` per invoice bar: the one allotted bar with the same `bar_no` and weight, each
/// allotted bar used at most once. No match, two or more matches, or a NULL allotted `bar_no` gives
/// [`UNMATCHED_BAR`].
fn match_bars(invoice: &[(String, i64)], allotted: &[AllottedBar]) -> Vec<BarId> {
    let mut used: Vec<i64> = Vec::new();
    invoice
        .iter()
        .map(|(no, weight)| {
            let mut hits = allotted
                .iter()
                .filter(|(_, w, b)| w == weight && b.as_deref() == Some(no.as_str()));
            match (hits.next(), hits.next()) {
                (Some((id, _, _)), None) if !used.contains(id) => {
                    used.push(*id);
                    BarId::new(*id)
                }
                _ => UNMATCHED_BAR,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(id: i64, weight: i64, no: Option<&str>) -> AllottedBar {
        (id, weight, no.map(str::to_owned))
    }

    #[test]
    fn cr087_allotted_amount_per_trade_half_up() {
        // 300000 e4 at 1500 + 9000000: 270045000.5 before the floor, so 270045000.
        assert_eq!(
            allotted_amount(&[(1, Some(1500), Some(9_000_000), 300_000)]),
            Ok(Some(Money::from_paise(270_045_000)))
        );
        // Two bars of one trade are summed before rounding; two trades are rounded apart.
        let one_trade = [
            (1, Some(1000), Some(4000), 1),
            (1, Some(1000), Some(4000), 1),
        ];
        assert_eq!(allotted_amount(&one_trade), Ok(Some(Money::from_paise(1))));
        let two_trades = [
            (1, Some(1000), Some(4000), 1),
            (2, Some(1000), Some(4000), 1),
        ];
        assert_eq!(allotted_amount(&two_trades), Ok(Some(Money::from_paise(2))));
        // Any trade without a rate: no amount.
        let missing = [
            (1, Some(1500), Some(9_000_000), 300_000),
            (2, Some(1500), None, 1),
        ];
        assert_eq!(allotted_amount(&missing), Ok(None));
        assert_eq!(allotted_amount(&[(1, None, Some(1), 1)]), Ok(None));
        // Too large for i64 paise: INTERNAL, no panic.
        let huge = [(1, Some(i64::MAX), Some(i64::MAX), i64::MAX)];
        assert_eq!(
            allotted_amount(&huge).map_err(|e| e.code),
            Err(ErrorCode::Internal)
        );
    }

    #[test]
    fn cr082_bars_match_exactly_once() {
        let allotted = [
            bar(1, 100, Some("A")),
            bar(2, 200, Some("B")),
            bar(3, 300, None),
        ];
        let inv = |rows: &[(&str, i64)]| -> Vec<(String, i64)> {
            rows.iter().map(|(n, w)| ((*n).to_owned(), *w)).collect()
        };
        assert_eq!(
            match_bars(&inv(&[("A", 100), ("B", 200)]), &allotted),
            [BarId::new(1), BarId::new(2)]
        );
        // Wrong weight, unknown bar_no, a NULL allotted bar_no: unmatched.
        assert_eq!(
            match_bars(&inv(&[("A", 101), ("C", 300)]), &allotted),
            [UNMATCHED_BAR, UNMATCHED_BAR]
        );
        // Two allotted bars with the same bar_no and weight: ambiguous.
        let twins = [bar(1, 100, Some("A")), bar(2, 100, Some("A"))];
        assert_eq!(match_bars(&inv(&[("A", 100)]), &twins), [UNMATCHED_BAR]);
        assert!(match_bars(&[], &allotted).is_empty());
    }
}

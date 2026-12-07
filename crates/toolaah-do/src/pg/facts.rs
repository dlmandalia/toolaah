//! `PgDoFactsLookup`: the read-only DO check facts over trade, allocation, bar and the linked
//! invoice with its `invoice_bar` rows (CR-082).

use sqlx::PgPool;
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
        let ids: Vec<i64> = trade_ids.iter().map(|t| t.get()).collect();
        let rows: Vec<(i64, bool, i64)> = sqlx::query_as(
            "SELECT id, price_state = 'OPEN_PRICED', counterparty_id FROM trade \
             WHERE id = ANY($1) AND NOT void ORDER BY id",
        )
        .bind(ids.as_slice())
        .fetch_all(&self.pool)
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
        .fetch_all(&self.pool)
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
            let ids = bars.iter().map(|(id, _, _)| BarId::new(*id)).collect();
            // No allotment amount column on main (defects.md (c)).
            Some(Allotment::new(ids, Totals::new(qty, Money::from_paise(0))))
        };
        let invoice = match link::resolve(&self.pool, &link::distinct_ids(trade_ids)).await? {
            Link::Unlinked => None,
            Link::Ambiguous => return Err(ambiguous()),
            Link::Linked(id) => Some(self.linked(id, &bars).await?),
        };
        // The collector facts are the request's; `DoChecks::checks` sets them (CR-086).
        Ok(DoFacts::new(trades, allotment, invoice, None, None))
    }
}

impl PgDoFactsLookup {
    /// The linked invoice: its number, its `invoice_bar` rows mapped to allotted bars, the sum of
    /// their weights and `payload.net_paise`.
    async fn linked(&self, id: i64, allotted: &[AllottedBar]) -> Result<LinkedInvoice, Error> {
        let (invoice_no, net): (String, Option<String>) =
            sqlx::query_as("SELECT invoice_no, payload ->> 'net_paise' FROM invoice WHERE id = $1")
                .bind(id)
                .fetch_one(&self.pool)
                .await
                .map_err(map)?;
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT bar_no, weight_e4 FROM invoice_bar WHERE invoice_id = $1 ORDER BY bar_no",
        )
        .bind(id)
        .fetch_all(&self.pool)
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

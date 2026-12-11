//! U2.65 M26 `pending_net` tests: the live-net term rows, their placement by grouping flags and the
//! api §7 working line `booked - delivered - netted = pending` (04-lld/12-delta-v061-api.md §7;
//! FR-157, FR-163). Pure Rust over rows built the way `NET_TERM_SQL` returns them, plus SQL text
//! checks; real-DB runs are U3.32.

mod line;
mod report;
mod sql;

use toolaah_read::pending_net::NetRow;

/// One `NET_TERM_SQL` row with the flags of its set.
pub struct Row;

impl Row {
    fn base(side: &str, booked: i64, delivered: i64, alloc: i64, netted: i64) -> NetRow {
        NetRow {
            g_party: false,
            g_date: false,
            g_commodity: false,
            party_id: None,
            side: side.to_string(),
            commodity_id: None,
            promised_date: None,
            booked,
            delivered,
            alloc,
            netted,
        }
    }

    /// `(party, promised_date, commodity, side)`: a date row, or 'No date' when `date` is `None`.
    pub fn date(
        party: i64,
        commodity: i64,
        date: Option<&str>,
        [booked, delivered, alloc, netted]: [i64; 4],
    ) -> NetRow {
        NetRow {
            party_id: Some(party),
            commodity_id: Some(commodity),
            promised_date: date.map(str::to_string),
            ..Row::base("sell", booked, delivered, alloc, netted)
        }
    }

    /// `(party, commodity, side)`: the commodity line.
    pub fn commodity(party: i64, commodity: i64, [b, d, a, n]: [i64; 4]) -> NetRow {
        NetRow {
            g_date: true,
            party_id: Some(party),
            commodity_id: Some(commodity),
            ..Row::base("sell", b, d, a, n)
        }
    }

    /// `(party, side)`: the section.
    pub fn section(party: i64, [b, d, a, n]: [i64; 4]) -> NetRow {
        NetRow {
            g_date: true,
            g_commodity: true,
            party_id: Some(party),
            ..Row::base("sell", b, d, a, n)
        }
    }

    /// `(side)`: grand per side.
    pub fn grand([b, d, a, n]: [i64; 4]) -> NetRow {
        NetRow {
            g_party: true,
            g_date: true,
            g_commodity: true,
            ..Row::base("sell", b, d, a, n)
        }
    }
}

/// HLD G-61-7 (1e-4 kg, silver = commodity 1, party 1 sell): T1 qty 5 actual 5.1 alloc 0.1 on
/// 2026-12-10; T2 qty 5 actual 4.7 alloc 0.1 with no date. Per row `[booked, delivered, alloc,
/// netted]` with `delivered = LEAST(actual, qty)` and `netted = GREATEST(qty - actual, 0) - alloc`.
pub fn golden_rows() -> Vec<NetRow> {
    let line = [100_000, 97_000, 2_000, 1_000];
    vec![
        Row::date(1, 1, Some("2026-12-10"), [50_000, 50_000, 1_000, -1_000]),
        Row::date(1, 1, None, [50_000, 47_000, 1_000, 2_000]),
        Row::commodity(1, 1, line),
        Row::section(1, line),
        Row::grand(line),
    ]
}

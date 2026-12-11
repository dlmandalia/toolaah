//! Report assembly from grouping rows: n1 'No date', m1 `incomplete_qty`, buy/sell sections, the
//! working line, the awaiting flag, the CR-062 `netted` term and the JSON body (data.md §3-4;
//! api.md §1; 12-delta-v061-api.md §7).

use toolaah_read::pending_delivery::Report;

use crate::{Row, fixture_rows};

#[test]
fn pending_delivery_sections_by_party_then_buy_before_sell() {
    let report = Report::from_rows(fixture_rows());
    let keys: Vec<(i64, &str)> = report
        .sections
        .iter()
        .map(|s| (s.party_id, s.side.as_str()))
        .collect();
    assert_eq!(keys, [(1, "buy"), (1, "sell"), (2, "buy"), (2, "sell")]);
    let grand: Vec<&str> = report.grand.iter().map(|g| g.side.as_str()).collect();
    assert_eq!(grand, ["buy", "sell"]);
}

#[test]
fn pending_delivery_n1_no_date_row_is_last_and_not_a_rollup() {
    let report = Report::from_rows(fixture_rows());
    let sell = &report.sections[1];
    assert_eq!((sell.party_id, sell.side.as_str()), (1, "sell"));
    let commodity = &sell.commodities[0];
    let dates: Vec<Option<&str>> = commodity
        .rows
        .iter()
        .map(|r| r.promised_date.as_deref())
        .collect();
    assert_eq!(dates, [Some("2026-12-10"), Some("2026-12-20"), None]);
    assert_eq!(commodity.rows[2].pending, 50_000);
    // The working line comes from the g_date = 1 rollup, not from the 'No date' row.
    assert_eq!(
        (commodity.booked, commodity.delivered, commodity.pending),
        (1_000_000, 350_000, 650_000)
    );
    let row_sum: i64 = commodity.rows.iter().map(|r| r.pending).sum();
    assert_eq!(row_sum, commodity.pending);
}

#[test]
fn pending_delivery_n1_no_date_row_omitted_when_zero() {
    let rows = vec![
        Row::date(1, "sell", 1, Some("2026-12-10"), 10),
        Row::date(1, "sell", 1, None, 0),
        Row::commodity(1, "sell", 1, 10, 0, 10),
        Row::section(1, "sell", 10, 0, 10),
        Row::grand("sell", 10, 0, 10),
    ];
    let report = Report::from_rows(rows);
    let dates: Vec<Option<&str>> = report.sections[0].commodities[0]
        .rows
        .iter()
        .map(|r| r.promised_date.as_deref())
        .collect();
    assert_eq!(dates, [Some("2026-12-10")]);
}

#[test]
fn pending_delivery_m1_incomplete_flag_from_incomplete_qty() {
    let report = Report::from_rows(fixture_rows());
    let p2_sell = &report.sections[3];
    assert_eq!((p2_sell.party_id, p2_sell.side.as_str()), (2, "sell"));
    assert_eq!(p2_sell.incomplete_qty, 200_000);
    assert!(p2_sell.incomplete());
    let rows = &p2_sell.commodities[0].rows;
    let no_date = rows.last().unwrap();
    assert_eq!(no_date.promised_date, None);
    assert_eq!(
        (no_date.pending, no_date.incomplete_qty),
        (200_000, 200_000)
    );
    assert!(no_date.incomplete());
    assert!(!rows[0].incomplete());
    assert!(!report.sections[0].incomplete());
}

#[test]
fn pending_delivery_awaiting_flag_on_open_ask_rows_carry_unflagged() {
    let report = Report::from_rows(fixture_rows());
    let p2_sell = &report.sections[3];
    assert!(p2_sell.short_awaiting_decision);
    let rows = &p2_sell.commodities[0].rows;
    assert_eq!(rows[0].promised_date.as_deref(), Some("2026-12-05"));
    assert!(rows[0].short_awaiting_decision);
    assert!(!rows[1].short_awaiting_decision);
    // FR-158 carry: ordinary pending 0.2, no flag.
    let p2_buy = &report.sections[2];
    assert_eq!(p2_buy.pending, 2_000);
    assert!(!p2_buy.short_awaiting_decision);
    assert!(!p2_buy.commodities[0].rows[0].short_awaiting_decision);
}

#[test]
fn pending_delivery_working_line_and_grand_equal_section_sums() {
    let report = Report::from_rows(fixture_rows());
    for s in &report.sections {
        assert_eq!(s.booked - s.delivered, s.pending, "section {s:?}");
        for c in &s.commodities {
            assert_eq!(c.booked - c.delivered, c.pending);
        }
    }
    for g in &report.grand {
        let sum: i64 = report
            .sections
            .iter()
            .filter(|s| s.side == g.side)
            .map(|s| s.pending)
            .sum();
        assert_eq!(g.pending, sum, "grand {}", g.side);
    }
}

#[test]
fn pending_delivery_json_body_shape() {
    let rows = vec![
        Row::date(1, "sell", 1, Some("2026-12-10"), 300_000),
        Row::date(1, "sell", 1, None, 50_000),
        Row::commodity(1, "sell", 1, 1_000_000, 650_000, 350_000),
        Row::section(1, "sell", 1_000_000, 650_000, 350_000),
        Row::grand("sell", 1_000_000, 650_000, 350_000),
    ];
    let json = Report::from_rows(rows).to_json();
    assert_eq!(
        json,
        concat!(
            r#"{"sections":[{"party_id":1,"side":"sell","booked":"1000000","delivered":"650000","pending":"350000","#,
            r#""incomplete":false,"short_awaiting_decision":false,"commodities":[{"commodity_id":1,"#,
            r#""booked":"1000000","delivered":"650000","pending":"350000","incomplete":false,"#,
            r#""short_awaiting_decision":false,"rows":["#,
            r#"{"promised_date":"2026-12-10","pending":"300000","incomplete_qty":"0","incomplete":false,"short_awaiting_decision":false},"#,
            r#"{"promised_date":null,"pending":"50000","incomplete_qty":"0","incomplete":false,"short_awaiting_decision":false}]}]}],"#,
            r#""grand":[{"side":"sell","booked":"1000000","delivered":"650000","pending":"350000"}]}"#
        )
    );
}

#[test]
fn pending_delivery_empty_report_json() {
    assert_eq!(
        Report::from_rows(Vec::new()).to_json(),
        r#"{"sections":[],"grand":[]}"#
    );
}

#[test]
fn pending_delivery_cr062_dated_zero_leaf_row_dropped() {
    let rows = vec![
        Row::date(1, "sell", 1, Some("2026-12-10"), 0),
        Row::date(1, "sell", 1, Some("2026-12-12"), 10),
        Row::netted(Row::commodity(1, "sell", 1, 20, 0, 10), 10),
        Row::netted(Row::section(1, "sell", 20, 0, 10), 10),
        Row::netted(Row::grand("sell", 20, 0, 10), 10),
    ];
    let report = Report::from_rows(rows);
    let dates: Vec<Option<&str>> = report.sections[0].commodities[0]
        .rows
        .iter()
        .map(|r| r.promised_date.as_deref())
        .collect();
    assert_eq!(dates, [Some("2026-12-12")]);
}

#[test]
fn pending_delivery_cr062_netted_from_its_grouping_row() {
    let rows = vec![
        Row::date(1, "sell", 1, Some("2026-12-10"), 1_000),
        Row::date(1, "sell", 1, None, 1_000),
        Row::netted(Row::commodity(1, "sell", 1, 100_000, 97_000, 2_000), 1_000),
        Row::netted(Row::section(1, "sell", 100_000, 97_000, 2_000), 1_000),
        Row::netted(Row::grand("sell", 100_000, 97_000, 2_000), 1_000),
    ];
    let report = Report::from_rows(rows);
    let section = &report.sections[0];
    let line = &section.commodities[0];
    let grand = &report.grand[0];
    assert_eq!(
        [section.netted, line.netted, grand.netted],
        [1_000, 1_000, 1_000]
    );
    for (b, d, n, p) in [
        (
            section.booked,
            section.delivered,
            section.netted,
            section.pending,
        ),
        (line.booked, line.delivered, line.netted, line.pending),
        (grand.booked, grand.delivered, grand.netted, grand.pending),
    ] {
        assert_eq!(b - d - n, p, "working line");
    }
}

#[test]
fn pending_delivery_cr062_json_netted_after_delivered() {
    let rows = vec![
        Row::date(1, "sell", 1, Some("2026-12-10"), 1_000),
        Row::date(1, "sell", 1, None, 1_000),
        Row::netted(Row::commodity(1, "sell", 1, 100_000, 97_000, 2_000), 1_000),
        Row::netted(Row::section(1, "sell", 100_000, 97_000, 2_000), 1_000),
        Row::netted(Row::grand("sell", 100_000, 97_000, 2_000), 1_000),
    ];
    let json = Report::from_rows(rows).to_json();
    assert_eq!(
        json,
        concat!(
            r#"{"sections":[{"party_id":1,"side":"sell","booked":"100000","delivered":"97000","netted":"1000","#,
            r#""pending":"2000","incomplete":false,"short_awaiting_decision":false,"commodities":[{"commodity_id":1,"#,
            r#""booked":"100000","delivered":"97000","netted":"1000","pending":"2000","incomplete":false,"#,
            r#""short_awaiting_decision":false,"rows":["#,
            r#"{"promised_date":"2026-12-10","pending":"1000","incomplete_qty":"0","incomplete":false,"short_awaiting_decision":false},"#,
            r#"{"promised_date":null,"pending":"1000","incomplete_qty":"0","incomplete":false,"short_awaiting_decision":false}]}]}],"#,
            r#""grand":[{"side":"sell","booked":"100000","delivered":"97000","netted":"1000","pending":"2000"}]}"#
        )
    );
    assert_eq!(json.matches(r#""netted""#).count(), 3);
}

#[test]
fn pending_delivery_cr062_json_negative_netted_is_written() {
    let rows = vec![
        Row::date(1, "sell", 1, None, 3),
        Row::netted(Row::commodity(1, "sell", 1, 1, 0, 3), -2),
        Row::netted(Row::section(1, "sell", 1, 0, 3), -2),
        Row::netted(Row::grand("sell", 1, 0, 3), -2),
    ];
    let json = Report::from_rows(rows).to_json();
    assert_eq!(json.matches(r#""delivered":"0","netted":"-2","#).count(), 3);
}

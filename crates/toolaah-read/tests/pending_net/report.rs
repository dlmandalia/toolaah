//! Placement of `NET_TERM_SQL` rows by grouping flags: grand per side, section per (party, side),
//! line per commodity, alloc date rows dated ascending then 'No date', `alloc = 0` dropped.

use toolaah_read::pending_net::NetReport;

use crate::{Row, golden_rows};

fn dates(report: &NetReport, section: usize, line: usize) -> Vec<(Option<&str>, i64)> {
    report.sections[section].lines[line]
        .dates
        .iter()
        .map(|r| (r.promised_date.as_deref(), r.alloc))
        .collect()
}

#[test]
fn pending_net_alloc_on_promised_date_then_no_date() {
    let report = NetReport::from_rows(golden_rows());
    assert_eq!(report.grand.len(), 1);
    assert_eq!(report.sections.len(), 1);
    assert_eq!(report.sections[0].lines.len(), 1);
    assert_eq!(
        dates(&report, 0, 0),
        [(Some("2026-12-10"), 1_000), (None, 1_000)]
    );
}

#[test]
fn pending_net_alloc_rows_dated_ascending_and_zero_dropped() {
    let rows = vec![
        Row::grand([150_000, 146_000, 3_000, 1_000]),
        Row::section(1, [150_000, 146_000, 3_000, 1_000]),
        Row::commodity(1, 1, [150_000, 146_000, 3_000, 1_000]),
        Row::date(1, 1, None, [50_000, 48_000, 1_000, 1_000]),
        Row::date(1, 1, Some("2026-12-20"), [50_000, 48_000, 2_000, 0]),
        // A member whose short is all netted: no alloc, so no date row.
        Row::date(1, 1, Some("2026-12-05"), [50_000, 50_000, 0, 0]),
    ];
    let report = NetReport::from_rows(rows);
    assert_eq!(
        dates(&report, 0, 0),
        [(Some("2026-12-20"), 2_000), (None, 1_000)]
    );
    let line = &report.sections[0].lines[0].total;
    assert_eq!(
        (line.booked, line.alloc, line.netted),
        (150_000, 3_000, 1_000)
    );
}

#[test]
fn pending_net_sections_by_party_then_side_and_lines_by_commodity() {
    let rows = vec![
        Row::grand([30, 0, 30, 0]),
        Row::section(2, [10, 0, 10, 0]),
        Row::commodity(2, 1, [10, 0, 10, 0]),
        Row::date(2, 1, None, [10, 0, 10, 0]),
        Row::section(1, [20, 0, 20, 0]),
        Row::commodity(1, 2, [5, 0, 5, 0]),
        Row::commodity(1, 1, [15, 0, 15, 0]),
        Row::date(1, 2, Some("2026-12-01"), [5, 0, 5, 0]),
        Row::date(1, 1, Some("2026-12-01"), [15, 0, 15, 0]),
    ];
    let report = NetReport::from_rows(rows);
    let parties: Vec<Option<i64>> = report.sections.iter().map(|s| s.total.party_id).collect();
    assert_eq!(parties, [Some(1), Some(2)]);
    let commodities: Vec<Option<i64>> = report.sections[0]
        .lines
        .iter()
        .map(|l| l.total.commodity_id)
        .collect();
    assert_eq!(commodities, [Some(1), Some(2)]);
    // Totals are the rows' own values, never a Rust sum of the levels below.
    assert_eq!(report.sections[0].total.booked, 20);
    assert_eq!(report.grand[0].booked, 30);
    assert_eq!(report.grand[0].side, "sell");
}

#[test]
fn pending_net_no_rows_is_empty() {
    let report = NetReport::from_rows(Vec::new());
    assert!(report.sections.is_empty());
    assert!(report.grand.is_empty());
}

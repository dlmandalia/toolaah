//! U2.55 (M22): pending-delivery WA body, help text and command grammar (FR-157, ADR-007;
//! 04-lld/10-delta-v053-api.md §2, §5, -data.md §3, §4). Every test name contains
//! `pending_delivery`, so `cargo test -p toolaah-notify -- pending_delivery` selects them all.
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use toolaah_notify::pending_delivery::{
    CommodityPending, DateRow, GrandLine, GrandTotals, MAX_TEXT, PartyPending,
    PendingDeliverySnapshot, is_pending_delivery_command, pending_delivery_body,
    pending_delivery_help, pending_delivery_lines, qty_text,
};
use toolaah_ports::{Error, ErrorCode};
use toolaah_types::{CommodityId, PartyId, Qty};

fn q(units: i64) -> Qty {
    Qty::from_e4(units * 10_000)
}

fn row(date: Option<&str>, pending: i64, incomplete: i64) -> DateRow {
    DateRow {
        promised_date: date.map(str::to_string),
        pending: q(pending),
        incomplete_qty: q(incomplete),
    }
}

fn commodity(
    id: i64,
    name: &str,
    unit: &str,
    (booked, delivered, pending): (i64, i64, i64),
    rows: Vec<DateRow>,
) -> CommodityPending {
    CommodityPending {
        commodity_id: CommodityId::new(id),
        commodity_name: name.to_string(),
        unit_code: unit.to_string(),
        booked: q(booked),
        delivered: q(delivered),
        netted: Qty::from_e4(0),
        pending: q(pending),
        rows,
    }
}

fn grand(id: i64, name: &str, unit: &str, (b, d, p): (i64, i64, i64)) -> GrandLine {
    GrandLine {
        commodity_id: CommodityId::new(id),
        commodity_name: name.to_string(),
        unit_code: unit.to_string(),
        booked: q(b),
        delivered: q(d),
        netted: Qty::from_e4(0),
        pending: q(p),
    }
}

/// PRD v0.55 party A: sell 100 − 35 = 65 (dated rows + 'No date' 5), buy 30 in its own section.
fn party_a() -> PartyPending {
    PartyPending {
        party_id: PartyId::new(1),
        party_name: "A Traders".to_string(),
        buy: vec![commodity(
            3,
            "Silver",
            "kg",
            (30, 0, 30),
            vec![row(Some("2026-12-10"), 30, 0)],
        )],
        sell: vec![commodity(
            3,
            "Silver",
            "kg",
            (100, 35, 65),
            vec![
                row(None, 5, 0),
                row(Some("2026-12-05"), 40, 0),
                row(Some("2026-12-08"), 20, 10),
            ],
        )],
    }
}

/// PRD v0.55 party B, in its own section.
fn party_b() -> PartyPending {
    PartyPending {
        party_id: PartyId::new(2),
        party_name: "B Metals".to_string(),
        buy: vec![],
        sell: vec![commodity(
            3,
            "Silver",
            "kg",
            (50, 10, 40),
            vec![row(Some("2026-12-06"), 40, 0), row(None, 0, 0)],
        )],
    }
}

/// The staff (all parties) PRD v0.55 snapshot.
fn prd_fixture() -> PendingDeliverySnapshot {
    PendingDeliverySnapshot {
        parties: vec![party_a(), party_b()],
        grand_totals: GrandTotals {
            buy: vec![grand(3, "Silver", "kg", (30, 0, 30))],
            sell: vec![grand(3, "Silver", "kg", (150, 45, 105))],
        },
    }
}

/// Party A's filtered snapshot: what the WA path hands M22 for A's JID.
fn party_a_only() -> PendingDeliverySnapshot {
    PendingDeliverySnapshot {
        parties: vec![party_a()],
        grand_totals: GrandTotals {
            buy: vec![grand(3, "Silver", "kg", (30, 0, 30))],
            sell: vec![grand(3, "Silver", "kg", (100, 35, 65))],
        },
    }
}

fn text(snapshot: &PendingDeliverySnapshot) -> String {
    pending_delivery_body(snapshot)
        .expect("pending_delivery_body")
        .join("\n")
}

fn position(lines: &[&str], needle: &str) -> usize {
    lines
        .iter()
        .position(|l| *l == needle)
        .unwrap_or_else(|| panic!("no line {needle:?} in {lines:#?}"))
}

fn validation<T: std::fmt::Debug>(out: Result<T, Error>) {
    match out {
        Err(e) => assert_eq!(e.code, ErrorCode::Validation, "{e}"),
        Ok(v) => panic!("expected VALIDATION, got Ok({v:?})"),
    }
}

/// PRD v0.55 fixture: A sell working line, dated rows in order, 'No date' 5 last, buy 30 apart.
#[test]
fn pending_delivery_prd_fixture_body() {
    let body = text(&prd_fixture());
    let lines: Vec<&str> = body.lines().collect();
    let a = position(&lines, "*A Traders*");
    let b = position(&lines, "*B Metals*");
    assert!(a < b, "parties keep the given order");

    let party_a = &lines[a..b];
    let buy = position(party_a, "Buy");
    let sell = position(party_a, "Sell");
    assert!(buy < sell, "Buy comes before Sell");
    assert_eq!(
        &party_a[buy + 1..sell],
        [
            "  Silver: 30.0000kg − 0.0000kg = 30.0000kg",
            "    2026-12-10: 30.0000kg",
        ],
        "the Buy 30 block stands alone"
    );
    assert_eq!(
        &party_a[sell + 1..],
        [
            "  Silver: 100.0000kg − 35.0000kg = 65.0000kg",
            "    2026-12-05: 40.0000kg",
            "    2026-12-08: 20.0000kg INCOMPLETE 10.0000kg",
            "    No date: 5.0000kg",
        ],
        "working line, dated rows as given, then No date last"
    );
    // Buy and sell are never netted: no line shows 65 − 30 = 35 as a pending figure.
    assert!(!body.contains("= 35.0000kg") && !body.contains(": 35.0000kg"));
    assert_eq!(lines.first(), Some(&"Pending delivery"));
}

/// A filtered snapshot renders only its own party; the staff snapshot renders both.
#[test]
fn pending_delivery_filtered_snapshot_only_party_a() {
    let body = text(&party_a_only());
    assert!(body.contains("A Traders"));
    assert!(!body.contains("B Metals"), "{body}");
    assert!(!body.contains("2026-12-06"), "{body}");
    assert!(body.contains("  Silver: 100.0000kg − 35.0000kg = 65.0000kg"));
}

#[test]
fn pending_delivery_staff_snapshot_all_parties() {
    let body = text(&prd_fixture());
    assert!(body.contains("*A Traders*"));
    assert!(body.contains("*B Metals*"));
}

/// INCOMPLETE only on flagged rows; a zero 'No date' row is left out.
#[test]
fn pending_delivery_incomplete_flag_and_zero_no_date() {
    let body = text(&prd_fixture());
    let flagged: Vec<&str> = body.lines().filter(|l| l.contains("INCOMPLETE")).collect();
    assert_eq!(flagged, ["    2026-12-08: 20.0000kg INCOMPLETE 10.0000kg"]);

    let lines: Vec<&str> = body.lines().collect();
    let b = position(&lines, "*B Metals*");
    let grand_at = position(&lines, "*Grand totals*");
    assert_eq!(
        &lines[b..grand_at],
        [
            "*B Metals*",
            "Sell",
            "  Silver: 50.0000kg − 10.0000kg = 40.0000kg",
            "    2026-12-06: 40.0000kg",
        ],
        "B has no Buy heading and no zero No date row"
    );
}

/// Grand totals per side, one line per commodity/unit as given, never summed.
#[test]
fn pending_delivery_grand_totals_per_commodity() {
    let mut snap = prd_fixture();
    snap.grand_totals.sell = vec![
        grand(3, "Silver", "kg", (150, 45, 105)),
        grand(4, "Gold", "g", (200, 0, 200)),
    ];
    let body = text(&snap);
    let lines: Vec<&str> = body.lines().collect();
    let grand_at = position(&lines, "*Grand totals*");
    assert_eq!(
        &lines[grand_at..],
        [
            "*Grand totals*",
            "Buy",
            "  Silver: 30.0000kg − 0.0000kg = 30.0000kg",
            "Sell",
            "  Silver: 150.0000kg − 45.0000kg = 105.0000kg",
            "  Gold: 200.0000g − 0.0000g = 200.0000g",
        ]
    );
}

#[test]
fn pending_delivery_empty_snapshot_one_message() {
    let snap = PendingDeliverySnapshot {
        parties: vec![],
        grand_totals: GrandTotals {
            buy: vec![],
            sell: vec![],
        },
    };
    assert_eq!(
        pending_delivery_body(&snap),
        Ok(vec!["Nothing is pending delivery.".to_string()])
    );
}

fn big_snapshot(parties: i64, commodities: i64) -> PendingDeliverySnapshot {
    let parties = (0..parties)
        .map(|p| PartyPending {
            party_id: PartyId::new(p),
            party_name: format!("Party number {p} Bullion Traders Private Limited"),
            buy: vec![],
            sell: (0..commodities)
                .map(|c| {
                    commodity(
                        c,
                        &format!("Commodity {c}"),
                        "kg",
                        (1_000 + c, 10, 990 + c),
                        vec![
                            row(Some("2026-12-01"), 500, 0),
                            row(Some("2026-12-02"), 490 + c, 7),
                            row(None, 0, 0),
                        ],
                    )
                })
                .collect(),
        })
        .collect();
    PendingDeliverySnapshot {
        parties,
        grand_totals: GrandTotals {
            buy: vec![],
            sell: vec![grand(0, "Commodity 0", "kg", (1, 1, 0))],
        },
    }
}

fn assert_split(snap: &PendingDeliverySnapshot) -> Vec<String> {
    let lines = pending_delivery_lines(snap).expect("pending_delivery_lines");
    let full: usize = lines.iter().map(|l| l.len() + 1).sum();
    assert!(full > MAX_TEXT, "fixture must exceed {MAX_TEXT} bytes");
    let messages = pending_delivery_body(snap).expect("pending_delivery_body");
    assert!(messages.len() > 1);
    for m in &messages {
        assert!(m.len() <= MAX_TEXT, "{} bytes", m.len());
        assert!(!m.is_empty() && !m.starts_with('\n') && !m.ends_with('\n'));
    }
    let joined = messages.join("\n");
    let rejoined: Vec<&str> = joined.lines().collect();
    assert_eq!(
        rejoined, lines,
        "joining the messages reproduces every line"
    );
    messages
}

/// Over 4096 bytes: split at line boundaries, every message <= 4096, nothing lost or split.
#[test]
fn pending_delivery_split_over_max_text() {
    let snap = big_snapshot(40, 3);
    let messages = assert_split(&snap);
    // Party sections fit in one message each, so every message after the first starts at a party heading.
    for m in &messages[1..] {
        assert!(
            m.starts_with("*Party number ") || m.starts_with("*Grand totals*"),
            "{m:.60}"
        );
    }
}

#[test]
fn pending_delivery_split_inside_one_party_section() {
    // One party whose section alone is over 4096 bytes is split between lines.
    assert_split(&big_snapshot(1, 60));
}

#[test]
fn pending_delivery_command_grammar() {
    for yes in [
        "pending",
        "  Pending   Delivery ",
        "/pending-delivery",
        "PENDINGDELIVERY",
        "pending delivery",
        "/pending",
        "\tpending\n delivery",
    ] {
        assert!(is_pending_delivery_command(yes), "{yes:?}");
    }
    for no in [
        "pending delivery 2026-12-01",
        "pending A Traders",
        "pendings",
        "",
        "   ",
        "//pending",
        "/ pending",
        "pending delivery please",
        "delivery",
    ] {
        assert!(!is_pending_delivery_command(no), "{no:?}");
    }
}

#[test]
fn pending_delivery_help_lists_tokens() {
    let help = pending_delivery_help();
    for token in [
        "pending delivery",
        "pending-delivery",
        "pendingdelivery",
        "pending",
    ] {
        assert!(help.lines().any(|l| l.trim() == token), "{token} in {help}");
    }
    assert!(!help.contains("2026") && !help.contains("400"), "{help}");
    assert!(help.contains("no date or party options"), "{help}");
    assert!(help.len() < MAX_TEXT);
}

#[test]
fn pending_delivery_qty_text_integer_only() {
    assert_eq!(qty_text(Qty::from_e4(0), "kg"), "0.0000kg");
    assert_eq!(qty_text(Qty::from_e4(50_000), "kg"), "5.0000kg");
    assert_eq!(qty_text(Qty::from_e4(12_345), "g"), "1.2345g");
    assert_eq!(
        qty_text(Qty::from_e4(1_234_567_890_000), "kg"),
        "12,34,56,789.0000kg"
    );
    assert_eq!(qty_text(Qty::from_e4(-50_001), "kg"), "−5.0001kg");
    assert_eq!(
        qty_text(Qty::from_e4(i64::MIN), "kg"),
        "−92,23,37,20,36,85,477.5808kg"
    );
}

/// Malformed input is VALIDATION with no output, as in `file_send`.
#[test]
fn pending_delivery_malformed_is_validation() {
    let mut blank_party = prd_fixture();
    blank_party.parties[0].party_name = "  ".to_string();
    validation(pending_delivery_body(&blank_party));

    let mut blank_commodity = prd_fixture();
    blank_commodity.parties[0].sell[0].commodity_name = String::new();
    validation(pending_delivery_body(&blank_commodity));

    let mut blank_unit = prd_fixture();
    blank_unit.grand_totals.buy[0].unit_code = " ".to_string();
    validation(pending_delivery_body(&blank_unit));

    let mut bad_date = prd_fixture();
    bad_date.parties[0].sell[0].rows[1].promised_date = Some("05/12/2026".to_string());
    validation(pending_delivery_body(&bad_date));

    let mut newline = prd_fixture();
    newline.parties[1].party_name = "B\nMetals".to_string();
    validation(pending_delivery_body(&newline));

    let mut long_line = prd_fixture();
    long_line.parties[0].party_name = "A".repeat(MAX_TEXT);
    validation(pending_delivery_body(&long_line));
}

/// api.md §7 v061 golden G-61-7 as a Silver kg grand line: T1 qty 5 delivered 5.1 and T2 qty 5
/// delivered 4.7 give booked 10, delivered 9.7, netted 0.1, pending 0.2 (e4 values).
fn g617_grand(netted: i64, pending: i64) -> GrandLine {
    GrandLine {
        commodity_id: CommodityId::new(3),
        commodity_name: "Silver".to_string(),
        unit_code: "kg".to_string(),
        booked: Qty::from_e4(100_000),
        delivered: Qty::from_e4(97_000),
        netted: Qty::from_e4(netted),
        pending: Qty::from_e4(pending),
    }
}

/// The same G-61-7 figures as a commodity working line with one dated row.
fn g617_commodity(netted: i64, pending: i64) -> CommodityPending {
    let g = g617_grand(netted, pending);
    CommodityPending {
        commodity_id: g.commodity_id,
        commodity_name: g.commodity_name,
        unit_code: g.unit_code,
        booked: g.booked,
        delivered: g.delivered,
        netted: g.netted,
        pending: g.pending,
        rows: vec![DateRow {
            promised_date: Some("2026-12-05".to_string()),
            pending: Qty::from_e4(2_000),
            incomplete_qty: Qty::from_e4(0),
        }],
    }
}

/// One party selling the given Silver line, with the given grand sell line.
fn netted_snapshot(line: CommodityPending, grand_line: GrandLine) -> PendingDeliverySnapshot {
    PendingDeliverySnapshot {
        parties: vec![PartyPending {
            party_id: PartyId::new(1),
            party_name: "A Traders".to_string(),
            buy: vec![],
            sell: vec![line],
        }],
        grand_totals: GrandTotals {
            buy: vec![],
            sell: vec![grand_line],
        },
    }
}

const G617_LINE: &str = "  Silver: 10.0000kg − 9.7000kg − 0.1000kg = 0.2000kg";

/// CR-066 G-61-7: the four-term working line on the commodity and the grand line.
#[test]
fn pending_delivery_netted_g61_7_four_terms() {
    let snap = netted_snapshot(g617_commodity(1_000, 2_000), g617_grand(1_000, 2_000));
    let lines = pending_delivery_lines(&snap).expect("pending_delivery_lines");
    let at: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| *l == G617_LINE)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(at.len(), 2, "{lines:#?}");
    let grand_at = lines
        .iter()
        .position(|l| l == "*Grand totals*")
        .expect("grand heading");
    assert!(at[0] < grand_at && at[1] > grand_at, "{lines:#?}");
    assert_eq!(lines[at[0] + 1], "    2026-12-05: 0.2000kg");
}

/// CR-066: netted 0 means absent; the three-term line is unchanged.
#[test]
fn pending_delivery_netted_zero_hidden() {
    let snap = party_a_only();
    assert_eq!(snap.parties[0].sell[0].netted.e4(), 0);
    let lines = pending_delivery_lines(&snap).expect("pending_delivery_lines");
    let silver: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("  Silver: 100.0000kg"))
        .collect();
    assert_eq!(
        silver,
        [
            "  Silver: 100.0000kg − 35.0000kg = 65.0000kg",
            "  Silver: 100.0000kg − 35.0000kg = 65.0000kg",
        ]
    );
}

/// CR-066: a negative netted is VALIDATION with no body, on a commodity or a grand line.
#[test]
fn pending_delivery_netted_negative_is_validation() {
    validation(pending_delivery_body(&netted_snapshot(
        g617_commodity(-1_000, 2_000),
        g617_grand(1_000, 2_000),
    )));
    validation(pending_delivery_body(&netted_snapshot(
        g617_commodity(1_000, 2_000),
        g617_grand(-1_000, 2_000),
    )));
    validation(pending_delivery_lines(&netted_snapshot(
        g617_commodity(-1_000, 2_000),
        g617_grand(1_000, 2_000),
    )));
}

/// CR-066: netted > 0 with booked − delivered − netted ≠ pending is VALIDATION with no body.
#[test]
fn pending_delivery_netted_identity_is_validation() {
    validation(pending_delivery_body(&netted_snapshot(
        g617_commodity(1_000, 3_000),
        g617_grand(1_000, 2_000),
    )));
    validation(pending_delivery_body(&netted_snapshot(
        g617_commodity(1_000, 2_000),
        g617_grand(1_000, 3_000),
    )));
    // An identity that overflows i64 is VALIDATION too, never a panic.
    let mut overflow = g617_grand(1, 0);
    overflow.booked = Qty::from_e4(i64::MIN);
    validation(pending_delivery_body(&netted_snapshot(
        g617_commodity(1_000, 2_000),
        overflow,
    )));
}

/// CR-066: buy and gold lines (netted 0) beside a netted sell line keep their three-term text.
#[test]
fn pending_delivery_netted_mixed_other_lines_unchanged() {
    let snap = PendingDeliverySnapshot {
        parties: vec![PartyPending {
            party_id: PartyId::new(1),
            party_name: "A Traders".to_string(),
            buy: vec![
                commodity(3, "Silver", "kg", (30, 0, 30), vec![]),
                commodity(4, "Gold", "g", (200, 0, 200), vec![]),
            ],
            sell: vec![g617_commodity(1_000, 2_000)],
        }],
        grand_totals: GrandTotals {
            buy: vec![
                grand(3, "Silver", "kg", (30, 0, 30)),
                grand(4, "Gold", "g", (200, 0, 200)),
            ],
            sell: vec![g617_grand(1_000, 2_000)],
        },
    };
    let body = text(&snap);
    let lines: Vec<&str> = body.lines().collect();
    let grand_at = position(&lines, "*Grand totals*");
    assert_eq!(
        &lines[1..grand_at],
        [
            "*A Traders*",
            "Buy",
            "  Silver: 30.0000kg − 0.0000kg = 30.0000kg",
            "  Gold: 200.0000g − 0.0000g = 200.0000g",
            "Sell",
            G617_LINE,
            "    2026-12-05: 0.2000kg",
        ]
    );
    assert_eq!(
        &lines[grand_at..],
        [
            "*Grand totals*",
            "Buy",
            "  Silver: 30.0000kg − 0.0000kg = 30.0000kg",
            "  Gold: 200.0000g − 0.0000g = 200.0000g",
            "Sell",
            G617_LINE,
        ]
    );
}

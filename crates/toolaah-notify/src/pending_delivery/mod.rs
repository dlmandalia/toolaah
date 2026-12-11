//! U2.55 (M22): pending-delivery WA body, help text and command grammar (FR-157, ADR-007;
//! 04-lld/10-delta-v053-api.md §2, §5; 10-delta-v053-data.md §3, §4).
//!
//! - [`pending_delivery_body`] renders exactly the snapshot it is handed (the party-filtered one on the
//!   WA path, all parties for staff): per-party sections, Buy before Sell and never netted, a working
//!   line `booked − delivered = pending` per commodity, dated rows as given, `No date` last and left out
//!   when 0, `INCOMPLETE` on flagged rows, then grand totals per side, one line per commodity/unit.
//! - A line with `netted` > 0 reads `booked − delivered − netted = pending` (12-delta-v061-api.md
//!   §7, CR-066); `netted` 0 means absent and the line is unchanged.
//! - [`is_pending_delivery_command`] is the api.md §2 grammar; anything else gets
//!   [`pending_delivery_help`], a normal reply and never 2026.
//!
//! Pure: no I/O, clock or DB, and no arithmetic on quantities (nothing is added across commodities
//! or units, ADR-007). The one exception is the v061 identity check within a single netted line:
//! `booked − delivered − netted = pending`, in integers, never across commodities or units.
//! Malformed input is `VALIDATION` with no output, as in `file_send`; a negative `netted`, or a
//! netted line whose identity does not hold, is malformed.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]

use std::fmt::Write as _;

use toolaah_ports::{Error, ErrorCode};
use toolaah_types::{CommodityId, PartyId, Qty};

/// Text cap for every built message (04-lld/01-budgets-core.md row M22).
pub const MAX_TEXT: usize = 4096;

// The snapshot types mirror 04-lld/10-delta-v053-api.md §1 and -data.md §3. They must be
// reconciled with contracts/openapi/paths/pending_delivery.yaml (U2.54) by the merger
// (evidence/U2.55/defects.md).

/// One report snapshot: party sections in order, then grand totals per side (api.md §1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingDeliverySnapshot {
    /// Party sections, rendered in the order given.
    pub parties: Vec<PartyPending>,
    /// Grand totals per side, one line per commodity/unit (ADR-007).
    pub grand_totals: GrandTotals,
}

/// One party's buy and sell sections, never netted (data.md §3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyPending {
    /// `trade.counterparty_id` (data.md §3).
    pub party_id: PartyId,
    /// Display name; the renderer makes no second lookup.
    pub party_name: String,
    /// Buy-side commodities; not shown when empty.
    pub buy: Vec<CommodityPending>,
    /// Sell-side commodities; not shown when empty.
    pub sell: Vec<CommodityPending>,
}

/// One commodity in a section: its working line and date rows (data.md §3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommodityPending {
    /// `commodity.id`.
    pub commodity_id: CommodityId,
    /// Display name.
    pub commodity_name: String,
    /// Unit of every quantity in this block.
    pub unit_code: String,
    /// Working line `booked`.
    pub booked: Qty,
    /// Working line `delivered`.
    pub delivered: Qty,
    /// Working line `netted` (api.md §7 v061), shown only if > 0; 0 means absent.
    pub netted: Qty,
    /// Working line `pending`.
    pub pending: Qty,
    /// Date rows as given; a `promised_date` of `None` is the 'No date' row.
    pub rows: Vec<DateRow>,
}

/// One date row (data.md §3 n1, m1).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DateRow {
    /// ISO `YYYY-MM-DD`, or `None` for 'No date'.
    pub promised_date: Option<String>,
    /// Pending on this date.
    pub pending: Qty,
    /// `SUM(pending)` of INCOMPLETE trades on this row; flagged when > 0.
    pub incomplete_qty: Qty,
}

/// Grand totals per side (data.md §3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrandTotals {
    /// Buy-side lines, one per commodity/unit.
    pub buy: Vec<GrandLine>,
    /// Sell-side lines, one per commodity/unit.
    pub sell: Vec<GrandLine>,
}

/// One grand-total line for one commodity/unit (ADR-007).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrandLine {
    /// `commodity.id`.
    pub commodity_id: CommodityId,
    /// Display name.
    pub commodity_name: String,
    /// Unit of the quantities.
    pub unit_code: String,
    /// Side total `booked`.
    pub booked: Qty,
    /// Side total `delivered`.
    pub delivered: Qty,
    /// Side total `netted` (api.md §7 v061), shown only if > 0; 0 means absent.
    pub netted: Qty,
    /// Side total `pending`.
    pub pending: Qty,
}

/// The accepted commands after normalising (api.md §2).
const COMMANDS: [&str; 4] = [
    "pending delivery",
    "pending-delivery",
    "pendingdelivery",
    "pending",
];

const EMPTY: &str = "Nothing is pending delivery.";
const MINUS: char = '\u{2212}';

fn invalid(detail: &'static str) -> Error {
    Error::new(ErrorCode::Validation, detail)
}

fn fmt_err(_: std::fmt::Error) -> Error {
    invalid("pending_delivery: text could not be built")
}

/// Formats a quantity like the UI's `formatQty` with no display precision: Indian digit groups,
/// 4 decimal places, `−` for negatives, then the unit code (`12,34,567.8900kg`). Integer-only.
pub fn qty_text(qty: Qty, unit_code: &str) -> String {
    let e4 = qty.e4();
    let abs = e4.unsigned_abs();
    let digits = (abs / 10_000).to_string();
    let mut out = String::new();
    if e4 < 0 {
        out.push(MINUS);
    }
    if digits.len() > 3 {
        let (head, tail) = digits.split_at(digits.len() - 3);
        let lead = head.len() % 2;
        if lead == 1 {
            out.push_str(&head[..1]);
        }
        for (i, pair) in head.as_bytes()[lead..].chunks(2).enumerate() {
            if i > 0 || lead == 1 {
                out.push(',');
            }
            out.push_str(&String::from_utf8_lossy(pair));
        }
        out.push(',');
        out.push_str(tail);
    } else {
        out.push_str(&digits);
    }
    let _ = write!(out, ".{:04}{unit_code}", abs % 10_000);
    out
}

/// A display name or unit: not blank and on one line.
fn check_text(s: &str, detail: &'static str) -> Result<(), Error> {
    if s.trim().is_empty() || s.chars().any(char::is_control) {
        return Err(invalid(detail));
    }
    Ok(())
}

fn check_date(date: &str) -> Result<(), Error> {
    let b = date.as_bytes();
    let shape = b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        });
    if !shape {
        return Err(invalid("pending_delivery: promised_date is not YYYY-MM-DD"));
    }
    Ok(())
}

/// A netted line must hold `booked − delivered − netted = pending` within itself (api.md §7 v061).
fn check_identity(booked: Qty, delivered: Qty, netted: Qty, pending: Qty) -> Result<(), Error> {
    let left = booked
        .e4()
        .checked_sub(delivered.e4())
        .and_then(|v| v.checked_sub(netted.e4()));
    if left != Some(pending.e4()) {
        return Err(invalid(
            "pending_delivery: booked − delivered − netted is not pending",
        ));
    }
    Ok(())
}

fn working(
    out: &mut Vec<String>,
    name: &str,
    unit: &str,
    (booked, delivered, netted, pending): (Qty, Qty, Qty, Qty),
) -> Result<(), Error> {
    check_text(name, "pending_delivery: commodity name is blank")?;
    check_text(unit, "pending_delivery: unit_code is blank")?;
    if netted.e4() < 0 {
        return Err(invalid("pending_delivery: netted is negative"));
    }
    let mut line = String::new();
    write!(
        line,
        "  {name}: {} {MINUS} {}",
        qty_text(booked, unit),
        qty_text(delivered, unit)
    )
    .map_err(fmt_err)?;
    // netted is shown only if > 0; at 0 the line is the v053 three-term form.
    if netted.e4() > 0 {
        check_identity(booked, delivered, netted, pending)?;
        write!(line, " {MINUS} {}", qty_text(netted, unit)).map_err(fmt_err)?;
    }
    write!(line, " = {}", qty_text(pending, unit)).map_err(fmt_err)?;
    out.push(line);
    Ok(())
}

fn date_line(out: &mut Vec<String>, label: &str, row: &DateRow, unit: &str) -> Result<(), Error> {
    let mut line = String::new();
    write!(line, "    {label}: {}", qty_text(row.pending, unit)).map_err(fmt_err)?;
    if row.incomplete_qty.e4() > 0 {
        write!(line, " INCOMPLETE {}", qty_text(row.incomplete_qty, unit)).map_err(fmt_err)?;
    }
    out.push(line);
    Ok(())
}

fn side(
    out: &mut Vec<String>,
    heading: &str,
    commodities: &[CommodityPending],
) -> Result<(), Error> {
    if commodities.is_empty() {
        return Ok(());
    }
    out.push(heading.to_string());
    for c in commodities {
        let unit = c.unit_code.as_str();
        working(
            out,
            &c.commodity_name,
            unit,
            (c.booked, c.delivered, c.netted, c.pending),
        )?;
        for row in &c.rows {
            if let Some(date) = &row.promised_date {
                check_date(date)?;
                date_line(out, date, row, unit)?;
            }
        }
        // 'No date' is its own row, always last, and left out when its pending is 0 (data.md §3 n1).
        for row in c.rows.iter().filter(|r| r.promised_date.is_none()) {
            if row.pending.e4() != 0 {
                date_line(out, "No date", row, unit)?;
            }
        }
    }
    Ok(())
}

fn grand_side(out: &mut Vec<String>, heading: &str, lines: &[GrandLine]) -> Result<(), Error> {
    if lines.is_empty() {
        return Ok(());
    }
    out.push(heading.to_string());
    for g in lines {
        working(
            out,
            &g.commodity_name,
            &g.unit_code,
            (g.booked, g.delivered, g.netted, g.pending),
        )?;
    }
    Ok(())
}

/// The body as blocks of lines: the title, one block per party, then the grand totals.
fn blocks(snapshot: &PendingDeliverySnapshot) -> Result<Vec<Vec<String>>, Error> {
    if snapshot.parties.is_empty() {
        return Ok(vec![vec![EMPTY.to_string()]]);
    }
    let mut out = vec![vec!["Pending delivery".to_string()]];
    for party in &snapshot.parties {
        check_text(&party.party_name, "pending_delivery: party_name is blank")?;
        let mut block = vec![format!("*{}*", party.party_name.trim())];
        side(&mut block, "Buy", &party.buy)?;
        side(&mut block, "Sell", &party.sell)?;
        out.push(block);
    }
    let mut grand = vec!["*Grand totals*".to_string()];
    grand_side(&mut grand, "Buy", &snapshot.grand_totals.buy)?;
    grand_side(&mut grand, "Sell", &snapshot.grand_totals.sell)?;
    out.push(grand);
    if out.iter().flatten().any(|l| l.len() > MAX_TEXT) {
        return Err(invalid("pending_delivery: a line is over 4096 bytes"));
    }
    Ok(out)
}

/// Every line of the WA body in order, before it is split into messages (api.md §5).
pub fn pending_delivery_lines(snapshot: &PendingDeliverySnapshot) -> Result<Vec<String>, Error> {
    Ok(blocks(snapshot)?.into_iter().flatten().collect())
}

/// Appends `line` to `msg`, starting a new message when it would pass [`MAX_TEXT`].
fn push_line(messages: &mut Vec<String>, msg: &mut String, line: &str) {
    if !msg.is_empty() && msg.len() + 1 + line.len() > MAX_TEXT {
        messages.push(std::mem::take(msg));
    }
    if !msg.is_empty() {
        msg.push('\n');
    }
    msg.push_str(line);
}

/// The WA body for exactly this snapshot (FR-157; api.md §5; data.md §3). Messages are at most
/// [`MAX_TEXT`] bytes, split between lines and, where a whole party section fits, between sections.
pub fn pending_delivery_body(snapshot: &PendingDeliverySnapshot) -> Result<Vec<String>, Error> {
    let mut messages = Vec::new();
    let mut msg = String::new();
    for block in blocks(snapshot)? {
        let size = block.iter().map(|l| l.len()).sum::<usize>() + block.len() - 1;
        let fits_here = msg.is_empty() || msg.len() + 1 + size <= MAX_TEXT;
        if !fits_here && size <= MAX_TEXT {
            messages.push(std::mem::take(&mut msg));
        }
        for line in &block {
            push_line(&mut messages, &mut msg, line);
        }
    }
    messages.push(msg);
    Ok(messages)
}

/// True only for an exact accepted command after trimming, collapsing whitespace, ASCII
/// lowercasing and stripping one leading `/` (api.md §2). A command plus a date or a party
/// name is not a command.
pub fn is_pending_delivery_command(text: &str) -> bool {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = collapsed.to_ascii_lowercase();
    let token = lower.strip_prefix('/').unwrap_or(&lower);
    COMMANDS.contains(&token)
}

/// The reply to any text that is not a command (api.md §2): the four commands and a note that
/// the report takes no options.
pub fn pending_delivery_help() -> String {
    let mut help =
        String::from("To get the pending-delivery report, send one of these on its own:\n");
    for command in COMMANDS {
        help.push_str(command);
        help.push('\n');
    }
    help.push_str(
        "The report has no date or party options. It always shows every promised date, with No date last.",
    );
    help
}

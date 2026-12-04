//! Report assembly from [`GroupRow`]s (data.md §3 n1, m1; api.md §1). Every total comes from its own
//! grouping set; nothing is added up in Rust.

use std::collections::BTreeMap;

use super::json::Obj;
use super::store::GroupRow;

/// The FR-157 report: per-party sections (buy and sell apart, never netted), then grand per side.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// By party id, then `buy` before `sell`.
    pub sections: Vec<Section>,
    /// `buy` before `sell`.
    pub grand: Vec<Grand>,
}

/// One party's buys or sells: the `(party, side)` set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Section {
    pub party_id: i64,
    pub side: String,
    pub booked: i64,
    pub delivered: i64,
    pub pending: i64,
    pub incomplete_qty: i64,
    pub short_awaiting_decision: bool,
    /// By commodity id.
    pub commodities: Vec<CommodityLine>,
}

/// The working line `booked - LEAST(delivered, booked) = pending`: the `(party, commodity, side)` set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommodityLine {
    pub commodity_id: i64,
    pub booked: i64,
    pub delivered: i64,
    pub pending: i64,
    pub incomplete_qty: i64,
    pub short_awaiting_decision: bool,
    /// Dated rows ascending, then 'No date' last (omitted when its pending is 0).
    pub rows: Vec<DateRow>,
}

/// A `(party, promised_date, commodity, side)` row; `promised_date: None` is 'No date'.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DateRow {
    pub promised_date: Option<String>,
    pub pending: i64,
    pub incomplete_qty: i64,
    pub short_awaiting_decision: bool,
}

/// Grand per side: the `(side)` set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grand {
    pub side: String,
    pub booked: i64,
    pub delivered: i64,
    pub pending: i64,
}

impl Section {
    /// `incomplete_qty > 0`.
    pub fn incomplete(&self) -> bool {
        self.incomplete_qty > 0
    }
}

impl CommodityLine {
    /// `incomplete_qty > 0`.
    pub fn incomplete(&self) -> bool {
        self.incomplete_qty > 0
    }
}

impl DateRow {
    /// `incomplete_qty > 0`.
    pub fn incomplete(&self) -> bool {
        self.incomplete_qty > 0
    }
}

/// Sort key of a date row: dated ascending, then 'No date'.
type DateKey = (bool, Option<String>);

impl Report {
    /// Places each row by its grouping flags (n1): `g_party` is grand; `g_commodity` is the section
    /// total; `g_date` is the commodity working line; else a date row, 'No date' when
    /// `promised_date` is null. A 'No date' row with pending 0 is dropped.
    pub fn from_rows(rows: Vec<GroupRow>) -> Report {
        let mut sections: BTreeMap<(i64, String), Section> = BTreeMap::new();
        let mut lines: BTreeMap<(i64, String, i64), CommodityLine> = BTreeMap::new();
        let mut dates: BTreeMap<(i64, String, i64, DateKey), DateRow> = BTreeMap::new();
        let mut grand: BTreeMap<String, Grand> = BTreeMap::new();
        for r in rows {
            let party = r.party_id.unwrap_or_default();
            let commodity = r.commodity_id.unwrap_or_default();
            if r.g_party {
                grand.insert(
                    r.side.clone(),
                    Grand {
                        side: r.side,
                        booked: r.booked,
                        delivered: r.delivered,
                        pending: r.pending,
                    },
                );
            } else if r.g_commodity {
                sections.insert(
                    (party, r.side.clone()),
                    Section {
                        party_id: party,
                        side: r.side,
                        booked: r.booked,
                        delivered: r.delivered,
                        pending: r.pending,
                        incomplete_qty: r.incomplete_qty,
                        short_awaiting_decision: r.short_awaiting_decision,
                        commodities: Vec::new(),
                    },
                );
            } else if r.g_date {
                lines.insert(
                    (party, r.side, commodity),
                    CommodityLine {
                        commodity_id: commodity,
                        booked: r.booked,
                        delivered: r.delivered,
                        pending: r.pending,
                        incomplete_qty: r.incomplete_qty,
                        short_awaiting_decision: r.short_awaiting_decision,
                        rows: Vec::new(),
                    },
                );
            } else if r.promised_date.is_some() || r.pending != 0 {
                let key = (r.promised_date.is_none(), r.promised_date.clone());
                dates.insert(
                    (party, r.side, commodity, key),
                    DateRow {
                        promised_date: r.promised_date,
                        pending: r.pending,
                        incomplete_qty: r.incomplete_qty,
                        short_awaiting_decision: r.short_awaiting_decision,
                    },
                );
            }
        }
        for ((party, side, commodity, _), row) in dates {
            if let Some(line) = lines.get_mut(&(party, side, commodity)) {
                line.rows.push(row);
            }
        }
        for ((party, side, _), line) in lines {
            if let Some(section) = sections.get_mut(&(party, side)) {
                section.commodities.push(line);
            }
        }
        Report {
            sections: sections.into_values().collect(),
            grand: grand.into_values().collect(),
        }
    }

    /// The 200 body: `{"sections":[...],"grand":[...]}` (api.md §1), qty as JSON strings.
    pub fn to_json(&self) -> String {
        let sections = self.sections.iter().map(section_json).collect();
        let grand = self
            .grand
            .iter()
            .map(|g| {
                Obj::new()
                    .str("side", &g.side)
                    .qty("booked", g.booked)
                    .qty("delivered", g.delivered)
                    .qty("pending", g.pending)
                    .finish()
            })
            .collect();
        Obj::new()
            .array("sections", sections)
            .array("grand", grand)
            .finish()
    }
}

fn section_json(s: &Section) -> String {
    let commodities = s
        .commodities
        .iter()
        .map(|c| {
            let rows = c
                .rows
                .iter()
                .map(|r| {
                    Obj::new()
                        .opt_str("promised_date", r.promised_date.as_deref())
                        .qty("pending", r.pending)
                        .qty("incomplete_qty", r.incomplete_qty)
                        .bool("incomplete", r.incomplete())
                        .bool("short_awaiting_decision", r.short_awaiting_decision)
                        .finish()
                })
                .collect();
            Obj::new()
                .int("commodity_id", c.commodity_id)
                .qty("booked", c.booked)
                .qty("delivered", c.delivered)
                .qty("pending", c.pending)
                .bool("incomplete", c.incomplete())
                .bool("short_awaiting_decision", c.short_awaiting_decision)
                .array("rows", rows)
                .finish()
        })
        .collect();
    Obj::new()
        .int("party_id", s.party_id)
        .str("side", &s.side)
        .qty("booked", s.booked)
        .qty("delivered", s.delivered)
        .qty("pending", s.pending)
        .bool("incomplete", s.incomplete())
        .bool("short_awaiting_decision", s.short_awaiting_decision)
        .array("commodities", commodities)
        .finish()
}

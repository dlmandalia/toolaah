//! Net term rows placed by grouping flags, like `pending_delivery::Report::from_rows`. Every total
//! comes from its own grouping set; nothing is added up in Rust.

use std::collections::BTreeMap;

/// One row of [`super::NET_TERM_SQL`]. The `g_*` flags are `GROUPING(...)` = 1 (rolled up).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetRow {
    /// `GROUPING(counterparty_id)`.
    pub g_party: bool,
    /// `GROUPING(promised_date)`.
    pub g_date: bool,
    /// `GROUPING(commodity_id)`.
    pub g_commodity: bool,
    /// `trade.counterparty_id`, `None` when rolled up.
    pub party_id: Option<i64>,
    /// `"buy"` or `"sell"`; never rolled up.
    pub side: String,
    /// `trade.commodity_id`, `None` when rolled up.
    pub commodity_id: Option<i64>,
    /// `"YYYY-MM-DD"`; `None` when rolled up or, with `g_date = false`, the 'No date' row.
    pub promised_date: Option<String>,
    /// `SUM(qty)` of the members, 1e-4 base unit.
    pub booked: i64,
    /// `SUM(LEAST(delivered_qty, qty))`.
    pub delivered: i64,
    /// `SUM(alloc_e4)`: the members' share of their nets' remaining short.
    pub alloc: i64,
    /// `SUM(GREATEST(qty - delivered_qty, 0)) - SUM(alloc_e4)`.
    pub netted: i64,
}

/// The net term per level: sections by party then side, grand per side.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetReport {
    /// By party id, then `buy` before `sell`.
    pub sections: Vec<NetSection>,
    /// The `(side)` rows, `buy` before `sell`.
    pub grand: Vec<NetRow>,
}

/// The `(party, side)` row and its commodity lines.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetSection {
    pub total: NetRow,
    /// By commodity id.
    pub lines: Vec<NetLine>,
}

/// The `(party, commodity, side)` row and its alloc date rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetLine {
    pub total: NetRow,
    /// Dated rows ascending, then 'No date'; only rows with `alloc > 0`.
    pub dates: Vec<NetRow>,
}

/// Sort key of a date row: dated ascending, then 'No date'.
type DateKey = (bool, Option<String>);

impl NetReport {
    /// Places each row by its grouping flags: `g_party` is grand; `g_commodity` is the section;
    /// `g_date` is the commodity line; else a date row, 'No date' when `promised_date` is null,
    /// kept only when its `alloc > 0`.
    pub fn from_rows(rows: Vec<NetRow>) -> NetReport {
        let mut sections: BTreeMap<(i64, String), NetSection> = BTreeMap::new();
        let mut lines: BTreeMap<(i64, String, i64), NetLine> = BTreeMap::new();
        let mut dates: BTreeMap<(i64, String, i64, DateKey), NetRow> = BTreeMap::new();
        let mut grand: BTreeMap<String, NetRow> = BTreeMap::new();
        for r in rows {
            let party = r.party_id.unwrap_or_default();
            let commodity = r.commodity_id.unwrap_or_default();
            if r.g_party {
                grand.insert(r.side.clone(), r);
            } else if r.g_commodity {
                sections.insert(
                    (party, r.side.clone()),
                    NetSection {
                        total: r,
                        lines: Vec::new(),
                    },
                );
            } else if r.g_date {
                lines.insert(
                    (party, r.side.clone(), commodity),
                    NetLine {
                        total: r,
                        dates: Vec::new(),
                    },
                );
            } else if r.alloc > 0 {
                let key = (r.promised_date.is_none(), r.promised_date.clone());
                dates.insert((party, r.side.clone(), commodity, key), r);
            }
        }
        for ((party, side, commodity, _), row) in dates {
            if let Some(line) = lines.get_mut(&(party, side, commodity)) {
                line.dates.push(row);
            }
        }
        for ((party, side, _), line) in lines {
            if let Some(section) = sections.get_mut(&(party, side)) {
                section.lines.push(line);
            }
        }
        NetReport {
            sections: sections.into_values().collect(),
            grand: grand.into_values().collect(),
        }
    }
}

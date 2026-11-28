//! Strict model shapes for the packing list and authority letter (see the
//! `pack` module docs).

use serde::Deserialize;
use toolaah_ports::RenderErr;

/// Packing list model.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PackingList {
    do_no: String,
    invoice_no: String,
    bars: Vec<Bar>,
}

/// One bar, as in `doc_extract.schema.json` `$defs.bar`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bar {
    bar_no: String,
    weight: String,
}

/// Authority letter model.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthorityLetter {
    do_no: String,
    party_name: String,
    collector_name: String,
    collector_id_last4: String,
}

/// Checks `model` is a valid packing list.
pub(super) fn check_packing_list(model: &str) -> Result<(), RenderErr> {
    let m: PackingList = serde_json::from_str(model).map_err(|_| RenderErr::Template)?;
    let bars_ok = m
        .bars
        .iter()
        .all(|b| !b.bar_no.is_empty() && is_weight(&b.weight));
    ok_if(!m.do_no.is_empty() && !m.invoice_no.is_empty() && !m.bars.is_empty() && bars_ok)
}

/// Checks `model` is a valid authority letter.
pub(super) fn check_authority_letter(model: &str) -> Result<(), RenderErr> {
    let m: AuthorityLetter = serde_json::from_str(model).map_err(|_| RenderErr::Template)?;
    let last4 = &m.collector_id_last4;
    let last4_ok = last4.len() == 4 && last4.bytes().all(|b| b.is_ascii_digit());
    ok_if(
        !m.do_no.is_empty() && !m.party_name.is_empty() && !m.collector_name.is_empty() && last4_ok,
    )
}

/// `^-?[0-9]+$` and within i64.
fn is_weight(w: &str) -> bool {
    let digits = w.strip_prefix('-').unwrap_or(w);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) && w.parse::<i64>().is_ok()
}

fn ok_if(valid: bool) -> Result<(), RenderErr> {
    if valid {
        Ok(())
    } else {
        Err(RenderErr::Template)
    }
}

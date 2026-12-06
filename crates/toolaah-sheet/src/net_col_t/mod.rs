#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::float_arithmetic,
    clippy::arithmetic_side_effects
)]
//! U2.64 M27 col T text of a net settlement event (04-lld/12-delta-v061-api.md §6, R-8, m6;
//! FR-162, FR-163): `inv {N|-} | {X} peti combined | net {EXTRA|SHORT} {kg} kg | {billed @rate |
//! price diff @rate | carry fwd}`, the combined template CR-065 parses back.
//!
//! Pure and integer-only. `{kg}` is `net_e4` for EXTRA and `net_short_e4` for both SHORT kinds,
//! printed with `max(display_dp, fewest exact decimals)` decimals (at most 4) and never rounded, so
//! the text parses back to the event's `_e4`. The rate uses Indian grouping with `.dd` only when
//! the paise are not 0. The text always starts with `inv `, so it is never a sheet formula.
//! Writing it to the sheet (M27 fan-out) is not here.

use std::fmt::Write as _;

/// Largest `{kg}` in 1e-4 kg the parser accepts (CR-065).
pub const MAX_KG_E4: i64 = 1_000_000_000;
/// Longest invoice number the parser accepts.
pub const MAX_INV_NO: usize = 32;

/// The FR-162 kind of the event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetColTKind {
    /// `EXTRA_BILLED`: `net EXTRA {net_e4} kg | billed @rate`.
    ExtraBilled,
    /// `SHORT_PRICE_DIFF`: `net SHORT {net_short_e4} kg | price diff @rate`.
    ShortPriceDiff,
    /// `SHORT_CARRY_FWD`: `net SHORT {net_short_e4} kg | carry fwd`.
    ShortCarryFwd,
}

/// The event snapshot col T renders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetColT<'a> {
    /// `after.inv_no` frozen at the event; `None` renders `inv -` (m6).
    pub inv_no: Option<&'a str>,
    /// `after.petis_combined`.
    pub petis: u32,
    pub kind: NetColTKind,
    /// `after.net_e4` (original).
    pub net_e4: i64,
    /// `after.net_short_e4` (= `p_rem`, R-8).
    pub net_short_e4: i64,
    /// `after.rate_paise`; needed for billed and price diff.
    pub rate_paise: Option<i64>,
    /// The commodity's `display_dp`; `None` prints the fewest exact decimals.
    pub display_dp: Option<i16>,
}

/// Why no text was rendered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetColTRefused {
    /// `inv_no` is not `[A-Za-z0-9/_.-]{1,32}`.
    InvNo,
    /// `petis` is 0.
    Petis,
    /// `{kg}` is outside `1..=1e9` (1e-4 kg).
    Kg,
    /// Billed or price diff with a missing or non-positive rate.
    Rate,
}

/// Renders col T, or refuses with no text.
pub fn render_net_col_t(t: &NetColT<'_>) -> Result<String, NetColTRefused> {
    let inv = match t.inv_no {
        None => "-",
        Some(n) if valid_inv_no(n) => n,
        Some(_) => return Err(NetColTRefused::InvNo),
    };
    if t.petis == 0 {
        return Err(NetColTRefused::Petis);
    }
    let (direction, kg_e4) = match t.kind {
        NetColTKind::ExtraBilled => ("EXTRA", t.net_e4),
        NetColTKind::ShortPriceDiff | NetColTKind::ShortCarryFwd => ("SHORT", t.net_short_e4),
    };
    if !(1..=MAX_KG_E4).contains(&kg_e4) {
        return Err(NetColTRefused::Kg);
    }
    let settle = match (t.kind, t.rate_paise) {
        (NetColTKind::ShortCarryFwd, _) => "carry fwd".to_owned(),
        (NetColTKind::ExtraBilled, Some(r)) if r > 0 => format!("billed @{}", rate_inr(r)),
        (NetColTKind::ShortPriceDiff, Some(r)) if r > 0 => format!("price diff @{}", rate_inr(r)),
        _ => return Err(NetColTRefused::Rate),
    };
    Ok(format!(
        "inv {inv} | {} peti combined | net {direction} {} kg | {settle}",
        t.petis,
        kg(kg_e4, t.display_dp)
    ))
}

fn valid_inv_no(n: &str) -> bool {
    (1..=MAX_INV_NO).contains(&n.len())
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'.' | b'-'))
}

/// `e4` (> 0) as kg with `max(display_dp, fewest exact decimals)` decimals, at most 4; only
/// trailing zeros are ever dropped.
fn kg(e4: i64, display_dp: Option<i16>) -> String {
    let whole = e4 / 10_000;
    let frac = e4 % 10_000;
    let mut exact: usize = 4;
    let mut f = frac;
    while exact > 0 && f % 10 == 0 {
        f /= 10;
        exact = exact.saturating_sub(1);
    }
    let dp = display_dp
        .and_then(|d| usize::try_from(d).ok())
        .unwrap_or(0)
        .clamp(exact, 4);
    let digits = format!("{frac:04}");
    match digits.get(..dp) {
        Some(d) if !d.is_empty() => format!("{whole}.{d}"),
        _ => whole.to_string(),
    }
}

/// Rupees with Indian grouping (last 3 digits, then groups of 2), `.dd` only when the paise are not
/// 0 (the `format_rate_inr` rule). `paise` > 0.
fn rate_inr(paise: i64) -> String {
    let rupees = paise / 100;
    let frac = paise % 100;
    let tail = rupees % 1000;
    let mut rest = rupees / 1000;
    let mut groups = Vec::new();
    while rest > 0 {
        groups.push(rest % 100);
        rest /= 100;
    }
    let mut out = String::new();
    match groups.pop() {
        None => {
            let _ = write!(out, "{tail}");
        }
        Some(first) => {
            let _ = write!(out, "{first}");
            while let Some(g) = groups.pop() {
                let _ = write!(out, ",{g:02}");
            }
            let _ = write!(out, ",{tail:03}");
        }
    }
    if frac != 0 {
        let _ = write!(out, ".{frac:02}");
    }
    out
}

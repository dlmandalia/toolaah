//! M08 payable: the Client Buy amount payable after TDS, in paise, always a
//! whole rupee (FR-45, FR-59, FR-130; G13, G18; 04-lld/06-delta-v032-data.md §2).
//!
//! Gross (bill at 103%) and TDS (ppm of the pre-GST bill) each round once to
//! whole rupees, .50 up, in `i128` with no floats. Pure, zero heap, never panics.

/// Default TDS rate, in parts per million (FR-59: 0.1%). Callers pass it; the
/// function never substitutes it.
pub const DEFAULT_TDS_PPM: u32 = 1_000;

/// Highest valid TDS rate, in parts per million (100%).
const MAX_TDS_PPM: u32 = 1_000_000;

/// Bill plus 3% GST, as a multiplier over `GROSS_STEP` (FR-130: bill x 1.03).
const GROSS_PCT: i128 = 103;

/// Half of `GROSS_STEP`: added before the floor so .50 rounds up (FR-45).
const GROSS_HALF: i128 = 5_000;

/// Paise per rupee times percent: turns `paise * 103` into whole rupees.
const GROSS_STEP: i128 = 10_000;

/// Half of `TDS_STEP`: added before the floor so .50 rounds up (FR-45).
const TDS_HALF: i128 = 50_000_000;

/// Paise per rupee times ppm: turns `paise * ppm` into whole rupees.
const TDS_STEP: i128 = 100_000_000;

/// Paise per rupee.
const PAISE_PER_RUPEE: i128 = 100;

/// Why `payable` returned no amount (G18: typed errors, never a panic).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PayableError {
    /// Gross, TDS or payable does not fit in `i64`.
    Overflow,
    /// `bill_paise < 0` or `tds_ppm > 1_000_000`.
    InvalidInput,
}

/// Client Buy payable in paise, a multiple of 100 (FR-45, FR-59, FR-130; G13,
/// G18; 04-lld/06-delta-v032-data.md §2). In this fixed order, all `i128`:
/// `gross = (b * 103 + 5_000) / 10_000 * 100`,
/// `tds = (b * ppm + 50_000_000) / 100_000_000 * 100`, `payable = gross - tds`.
/// `InvalidInput` if `bill_paise < 0` or `tds_ppm > 1_000_000`; `Overflow` if
/// any of the three steps does not fit in `i64`.
pub fn payable(bill_paise: i64, tds_ppm: u32) -> Result<i64, PayableError> {
    if bill_paise < 0 || tds_ppm > MAX_TDS_PPM {
        return Err(PayableError::InvalidInput);
    }
    let b = i128::from(bill_paise);
    let gross = whole_rupees(b, GROSS_PCT, GROSS_HALF, GROSS_STEP)?;
    let tds = whole_rupees(b, i128::from(tds_ppm), TDS_HALF, TDS_STEP)?;
    let net = gross.checked_sub(tds).ok_or(PayableError::Overflow)?;
    i64::try_from(net).map_err(|_| PayableError::Overflow)
}

/// `(b * rate + half) / step * 100`, checked, and required to fit in `i64`.
fn whole_rupees(b: i128, rate: i128, half: i128, step: i128) -> Result<i128, PayableError> {
    b.checked_mul(rate)
        .and_then(|n| n.checked_add(half))
        .and_then(|n| n.checked_div(step))
        .and_then(|n| n.checked_mul(PAISE_PER_RUPEE))
        .ok_or(PayableError::Overflow)
        .and_then(fits_i64)
}

/// `Overflow` unless `v` fits in `i64` (data §2: a step exceeds i64).
fn fits_i64(v: i128) -> Result<i128, PayableError> {
    i64::try_from(v)
        .map(i128::from)
        .map_err(|_| PayableError::Overflow)
}

//! M08 payable: the Client Buy amount payable after TDS, in paise, always a
//! whole rupee (FR-45, FR-59, FR-130; G13, G18; 04-lld/06-delta-v032-data.md §2).
//!
//! Gross (bill at 103%) and TDS (ppm of the pre-GST bill) each round once to
//! whole rupees, .50 up, in `i128` with no floats. Pure, zero heap, never panics.
//!
//! `reconcile_printed` (CR-105, ADR-031 §3): the stored and shown payable is
//! always the printed invoice grand total. It also returns the round-once gross
//! and a non-blocking WARN when gross and printed total differ by more than 100
//! paise (exactly 100 does not warn; 101 does).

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
    /// `bill_paise < 0`, `tds_ppm > 1_000_000` or `printed_total_paise < 0`.
    InvalidInput,
    /// The printed invoice grand total is missing. Callers map it to 1001
    /// VALIDATION on that field (04-lld/00-error-codes.md).
    MissingPrintedTotal,
}

/// Payable reconciled with the printed invoice grand total (CR-105, ADR-031 §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrintedPayable {
    /// Always the printed invoice grand total, in paise.
    pub payable_paise: i64,
    /// Round-once gross (bill x 1.03, rounded once to whole rupees), in paise.
    pub gross_paise: i64,
    /// Set only when `|gross_paise - payable_paise| > 100`.
    pub warn: Option<PayableWarn>,
}

/// Gross and printed total differ by more than 100 paise. Non-blocking: the
/// printed total is still the payable, and the caller logs this WARN.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PayableWarn {
    /// `gross_paise - printed_total_paise`, signed.
    pub diff_paise: i64,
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

/// Highest `|gross - printed|`, in paise, that does not warn (ADR-031 §3: ₹1).
const WARN_ABOVE_PAISE: i128 = 100;

/// Payable is the printed invoice grand total (CR-105, ADR-031 §3). Gross uses
/// the same round-once step as `payable`; `warn` is set when it differs from the
/// printed total by more than 100 paise, and never becomes an error. In order:
/// `MissingPrintedTotal` if `printed_total_paise` is `None`; `InvalidInput` if
/// `bill_paise < 0` or `printed_total_paise < 0`; `Overflow` if gross does not
/// fit in `i64`.
pub fn reconcile_printed(
    bill_paise: i64,
    printed_total_paise: Option<i64>,
) -> Result<PrintedPayable, PayableError> {
    let printed = printed_total_paise.ok_or(PayableError::MissingPrintedTotal)?;
    if bill_paise < 0 || printed < 0 {
        return Err(PayableError::InvalidInput);
    }
    let gross = whole_rupees(i128::from(bill_paise), GROSS_PCT, GROSS_HALF, GROSS_STEP)?;
    let diff = gross
        .checked_sub(i128::from(printed))
        .ok_or(PayableError::Overflow)?;
    let warn = if diff.checked_abs().ok_or(PayableError::Overflow)? > WARN_ABOVE_PAISE {
        let diff_paise = i64::try_from(diff).map_err(|_| PayableError::Overflow)?;
        Some(PayableWarn { diff_paise })
    } else {
        None
    };
    Ok(PrintedPayable {
        payable_paise: printed,
        gross_paise: i64::try_from(gross).map_err(|_| PayableError::Overflow)?,
        warn,
    })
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

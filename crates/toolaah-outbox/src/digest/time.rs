//! 21:00 IST on an IST date as a UTC instant, with checked arithmetic (contracts/clock; 03-hld-test §4).

use toolaah_clock::{IstDate, UtcTime};

use super::{DIGEST_HOUR_IST, DIGEST_MINUTE_IST, IST_OFFSET_MINUTES};

const MICROS_PER_MINUTE: i64 = 60_000_000;
const MICROS_PER_DAY: i64 = 86_400_000_000;

/// Days since 1970-01-01 of a Gregorian date (H. Hinnant's days_from_civil, the inverse of
/// `civil_from_days` in contracts/clock), or `None` on overflow.
pub(super) fn days_from_civil(date: IstDate) -> Option<i64> {
    let y = i64::from(date.year).checked_sub(i64::from(date.month <= 2))?;
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = i64::from(date.month).checked_add(9)?.rem_euclid(12);
    let doy = (153 * mp + 2) / 5 + i64::from(date.day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era.checked_mul(146_097)?
        .checked_add(doe)?
        .checked_sub(719_468)
}

/// 21:00 IST on the IST day `days` after 1970-01-01, as UTC, or `None` on overflow.
pub(super) fn due_on_day(days: i64) -> Option<UtcTime> {
    let local_minutes = i64::from(DIGEST_HOUR_IST * 60 + DIGEST_MINUTE_IST);
    let utc_minutes = local_minutes.checked_sub(i64::from(IST_OFFSET_MINUTES))?;
    let micros = days
        .checked_mul(MICROS_PER_DAY)?
        .checked_add(utc_minutes.checked_mul(MICROS_PER_MINUTE)?)?;
    Some(UtcTime::from_unix_micros(micros))
}

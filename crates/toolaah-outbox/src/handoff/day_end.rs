//! `outbox.trading_day_end` (FR-135, `HH:MM` IST) and the first day end strictly after `held_at`,
//! with checked arithmetic (04-lld/06-delta-v032-txn.md §2 expire txn; contracts/clock IST +05:30).

use toolaah_clock::UtcTime;

/// IST is UTC+05:30 with no DST (contracts/clock).
const IST_OFFSET_MINUTES: i64 = 5 * 60 + 30;
const MICROS_PER_MINUTE: i64 = 60_000_000;
const MICROS_PER_DAY: i64 = 86_400_000_000;

/// Minutes after IST midnight of `value`, which must be exactly `HH:MM` in 00:00-23:59.
pub(super) fn parse_hhmm(value: &str) -> Option<i64> {
    let (h, m) = value.split_once(':')?;
    if h.len() != 2 || m.len() != 2 || !(h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit())) {
        return None;
    }
    let (h, m) = (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// The first instant at IST wall time `minutes` strictly after `held_at`, or `None` on overflow.
pub(super) fn day_end_after(held_at: UtcTime, minutes: i64) -> Option<UtcTime> {
    let offset = IST_OFFSET_MINUTES.checked_mul(MICROS_PER_MINUTE)?;
    let local = held_at.unix_micros().checked_add(offset)?;
    let midnight = local
        .div_euclid(MICROS_PER_DAY)
        .checked_mul(MICROS_PER_DAY)?;
    let mut end = midnight.checked_add(minutes.checked_mul(MICROS_PER_MINUTE)?)?;
    if end <= local {
        end = end.checked_add(MICROS_PER_DAY)?;
    }
    Some(UtcTime::from_unix_micros(end.checked_sub(offset)?))
}

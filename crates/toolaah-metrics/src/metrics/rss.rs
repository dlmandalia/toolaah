//! RSS classifier for NFR-19: alarm at 850 MiB, limit 1 GiB (04-lld/01-budgets-common.md §2).

use toolaah_ports::{Error, ErrorCode, FieldErr};

/// Alarm threshold, 850 MiB (04-lld/01-budgets-common.md §2, M35).
pub const RSS_ALARM_BYTES: i64 = 850 * 1024 * 1024;

/// Core RSS limit, 1 GiB (NFR-19; the container limit `1g`).
pub const RSS_LIMIT_BYTES: i64 = 1024 * 1024 * 1024;

/// Where an RSS sample falls against the thresholds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RssLevel {
    /// Below `RSS_ALARM_BYTES`.
    Ok,
    /// From `RSS_ALARM_BYTES` up to and including `RSS_LIMIT_BYTES`.
    Alarm,
    /// Above `RSS_LIMIT_BYTES`.
    OverLimit,
}

/// Classifies `rss_bytes`; a negative value is `VALIDATION`.
pub fn classify_rss(rss_bytes: i64) -> Result<RssLevel, Error> {
    if rss_bytes < 0 {
        let mut err = Error::new(ErrorCode::Validation, "rss_bytes is negative");
        err.fields.push(FieldErr::new("rss_bytes", "non_negative"));
        return Err(err);
    }
    Ok(if rss_bytes < RSS_ALARM_BYTES {
        RssLevel::Ok
    } else if rss_bytes <= RSS_LIMIT_BYTES {
        RssLevel::Alarm
    } else {
        RssLevel::OverLimit
    })
}

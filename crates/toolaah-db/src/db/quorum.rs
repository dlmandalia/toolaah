//! Quorum pre-check: `vps` sync standby streaming, flush lag <= 50 ms, cached <= 1 s
//! (04-lld/00-contracts-db-ledger.md §3; ADR-006).

use std::time::Duration;

use sqlx::PgPool;
use toolaah_ports::{Error, ErrorCode, Mono};

/// A probe result is reused for less than this (04-lld/00-contracts-db-ledger.md §3).
const CACHE_FOR: Duration = Duration::from_secs(1);
/// Largest standby flush lag that still holds quorum (04-lld/00-contracts-db-ledger.md §3).
const MAX_FLUSH_LAG: Duration = Duration::from_millis(50);

/// Last probe result and when it ran, on the `Clock` port's monotonic time.
#[derive(Debug, Default)]
pub struct QuorumCache {
    last: Option<(Mono, bool)>,
}

impl QuorumCache {
    /// The cached result while it is younger than 1 s, else `None` (probe again).
    pub fn get(&self, now: Mono) -> Option<bool> {
        let (at, ok) = self.last?;
        match now.as_duration().checked_sub(at.as_duration()) {
            Some(age) if age < CACHE_FOR => Some(ok),
            _ => None,
        }
    }

    /// Stores a probe result taken at `now`.
    pub fn put(&mut self, now: Mono, ok: bool) {
        self.last = Some((now, ok));
    }
}

/// A `pg_stat_replication` row holds quorum when streaming, synchronous and flush lag <= 50 ms.
pub(crate) fn row_ok(state: &str, sync_state: &str, flush_lag: Option<Duration>) -> bool {
    state == "streaming" && sync_state == "sync" && flush_lag.is_none_or(|l| l <= MAX_FLUSH_LAG)
}

/// Reads `pg_stat_replication` on the primary for `standby`; any failure is `QUORUM_LOST`, never a
/// fallback to async commit (04-lld/00-contracts-db-ledger.md §3; ADR-006).
pub(crate) async fn probe(pool: &PgPool, standby: &str) -> Result<(), Error> {
    let rows: Vec<(Option<String>, Option<String>, Option<i64>)> = sqlx::query_as(
        "SELECT state, sync_state, (EXTRACT(EPOCH FROM flush_lag) * 1000000)::bigint \
         FROM pg_stat_replication WHERE application_name = $1",
    )
    .bind(standby)
    .fetch_all(pool)
    .await
    .map_err(|e| Error::new(ErrorCode::QuorumLost, format!("quorum probe failed: {e}")))?;
    let held = rows.iter().any(|(state, sync_state, lag_us)| {
        let lag = lag_us.map(|us| Duration::from_micros(u64::try_from(us).unwrap_or(0)));
        row_ok(
            state.as_deref().unwrap_or(""),
            sync_state.as_deref().unwrap_or(""),
            lag,
        )
    });
    if held {
        Ok(())
    } else {
        Err(Error::new(
            ErrorCode::QuorumLost,
            format!("standby {standby} not streaming in sync with flush lag <= 50 ms"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use toolaah_ports::Mono;

    fn at(ms: u64) -> Mono {
        Mono::from_duration(Duration::from_millis(ms))
    }

    #[test]
    fn quorum_cache_serves_under_1s_and_reprobes_at_1s() {
        fn check(cache: &mut QuorumCache, probes: &mut u32, now: Mono) -> bool {
            if let Some(ok) = cache.get(now) {
                return ok;
            }
            *probes += 1;
            cache.put(now, true);
            true
        }
        let mut cache = QuorumCache::default();
        let mut probes = 0;
        assert!(check(&mut cache, &mut probes, at(0)));
        assert!(check(&mut cache, &mut probes, at(999)));
        assert_eq!(probes, 1);
        assert!(check(&mut cache, &mut probes, at(1000)));
        assert_eq!(probes, 2);
    }

    #[test]
    fn quorum_cache_keeps_failures_too() {
        let mut cache = QuorumCache::default();
        assert_eq!(cache.get(at(5)), None);
        cache.put(at(5), false);
        assert_eq!(cache.get(at(500)), Some(false));
        assert_eq!(cache.get(at(1005)), None);
    }

    #[test]
    fn quorum_row_rules() {
        let lag = |ms| Some(Duration::from_millis(ms));
        assert!(row_ok("streaming", "sync", None));
        assert!(row_ok("streaming", "sync", lag(50)));
        assert!(!row_ok("streaming", "sync", lag(51)));
        assert!(!row_ok("catchup", "sync", None));
        assert!(!row_ok("streaming", "async", None));
        assert!(!row_ok("streaming", "potential", lag(1)));
    }
}

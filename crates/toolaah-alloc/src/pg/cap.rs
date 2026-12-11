//! The M11 bar cap for the commit and re-allot snapshots (U2.00d defect #6; ruling 05-12 12:45
//! IST, ADR-012-m11 item 8).

use crate::bar_cap::CapHit;

/// The most bars M11 takes in `SolveInput::bars`, pinned bars included (CR-044, ADR-012-m11).
/// Must stay equal to `MAX_BARS` in `toolaah-alloc-engine` `least_excess`, which this crate does
/// not depend on.
pub(crate) const SOLVER_MAX_BARS: usize = 128;

/// Every `kept` bar, then the lowest-id `free` bars while the total stays at or below `limit`,
/// sorted by bar id. Kept bars over `limit` are all kept and no free bar is added; M11 then
/// rejects the input. When a free bar is left out, the [`CapHit`] carries the free-bar count before
/// the cut, so the caller logs the hit and words an infeasible solve as "narrow by lot" (CR-106).
pub(crate) fn cap_bars<T>(
    kept: Vec<T>,
    mut free: Vec<T>,
    limit: usize,
    id: impl Fn(&T) -> i64,
) -> (Vec<T>, Option<CapHit>) {
    let free_bars = free.len();
    free.sort_unstable_by_key(&id);
    free.truncate(limit.saturating_sub(kept.len()));
    let hit = (free.len() < free_bars).then_some(CapHit { free_bars });
    let mut bars = kept;
    bars.extend(free);
    bars.sort_unstable_by_key(id);
    (bars, hit)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(from: i64, n: usize) -> Vec<i64> {
        (from..).take(n).collect()
    }

    fn cap(kept: Vec<i64>, free: Vec<i64>) -> (Vec<i64>, Option<CapHit>) {
        cap_bars(kept, free, SOLVER_MAX_BARS, |b| *b)
    }

    fn hit(free_bars: usize) -> Option<CapHit> {
        Some(CapHit { free_bars })
    }

    #[test]
    fn cap_no_kept_limit_free_keeps_all() {
        let all = ids(1, SOLVER_MAX_BARS);
        assert_eq!(cap(Vec::new(), all.clone()), (all, None));
    }

    #[test]
    fn cap_no_kept_limit_plus_one_free_drops_highest_id() {
        let free = ids(1, SOLVER_MAX_BARS + 1);
        assert_eq!(
            cap(Vec::new(), free),
            (ids(1, SOLVER_MAX_BARS), hit(SOLVER_MAX_BARS + 1))
        );
    }

    #[test]
    fn cap_no_kept_1000_free_keeps_lowest_ids() {
        let mut free = ids(1, 1000);
        free.reverse();
        assert_eq!(cap(Vec::new(), free), (ids(1, SOLVER_MAX_BARS), hit(1000)));
    }

    #[test]
    fn cap_kept_plus_free_overflow_fills_to_limit() {
        // Kept 500..=502 sit above the free ids; free 1..=300 fill the other places.
        let kept = vec![502, 500, 501];
        let (got, got_hit) = cap(kept, ids(1, 300));
        let mut want = ids(1, SOLVER_MAX_BARS - 3);
        want.extend([500, 501, 502]);
        assert_eq!(got, want);
        assert_eq!(got.len(), SOLVER_MAX_BARS);
        assert_eq!(got_hit, hit(300));
    }

    #[test]
    fn cap_3_kept_125_free_is_no_hit() {
        let kept = ids(1000, 3);
        let (got, got_hit) = cap(kept, ids(1, SOLVER_MAX_BARS - 3));
        assert_eq!(got.len(), SOLVER_MAX_BARS);
        assert_eq!(got_hit, None);
    }

    #[test]
    fn cap_3_kept_126_free_is_a_hit() {
        let kept = ids(1000, 3);
        let (got, got_hit) = cap(kept, ids(1, SOLVER_MAX_BARS - 2));
        let mut want = ids(1, SOLVER_MAX_BARS - 3);
        want.extend(ids(1000, 3));
        assert_eq!(got, want);
        assert_eq!(got_hit, hit(126));
    }

    #[test]
    fn cap_limit_kept_adds_no_free() {
        let kept = ids(1000, SOLVER_MAX_BARS);
        assert_eq!(cap(kept.clone(), ids(1, 10)), (kept, hit(10)));
    }

    #[test]
    fn cap_limit_plus_one_kept_keeps_all_kept_and_no_free() {
        let kept = ids(1000, SOLVER_MAX_BARS + 1);
        assert_eq!(cap(kept.clone(), ids(1, 10)), (kept, hit(10)));
    }

    #[test]
    fn cap_limit_kept_no_free_is_no_hit() {
        let kept = ids(1000, SOLVER_MAX_BARS + 1);
        assert_eq!(cap(kept.clone(), Vec::new()), (kept, None));
    }

    #[test]
    fn cap_under_limit_is_the_sorted_merge() {
        assert_eq!(
            cap(vec![4, 2], vec![5, 1, 3]),
            (vec![1, 2, 3, 4, 5], None)
        );
    }
}

//! CR-106 (ADR-031 §4): the M11 bar cap keeps its window of 128 bars, but a cap hit is no longer
//! silent. Every snapshot that dropped a free bar and goes on to a solve writes one
//! `allotment_bar_cap_hit=1` line with the free-bar count, and an infeasible capped solve returns
//! [`NARROW_BY_LOT`] instead of the plain "no plan" text.

/// The cap step dropped at least one free bar (CR-106, ADR-031 §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CapHit {
    /// Free bars before the cut; kept and pinned bars are not counted.
    pub free_bars: usize,
}

/// The error detail of an infeasible solve after a cap hit; the text is fixed by ADR-031 §4.
pub const NARROW_BY_LOT: &str = "more than 128 free bars, narrow by lot";

/// The stderr line of one cap hit, in the `<crate>: key=value` convention.
pub fn cap_hit_line(hit: CapHit) -> String {
    format!(
        "toolaah-alloc: allotment_bar_cap_hit=1 free_bars={}",
        hit.free_bars
    )
}

/// Where a cap hit is logged; a seam so tests can record hits instead of capturing stderr.
pub trait CapLog: Send + Sync {
    /// Called once per capped snapshot that is solved.
    fn cap_hit(&self, hit: CapHit);
}

/// The production [`CapLog`]: one [`cap_hit_line`] on stderr.
pub struct StderrCapLog;

impl CapLog for StderrCapLog {
    fn cap_hit(&self, hit: CapHit) {
        eprintln!("{}", cap_hit_line(hit));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_cap_line_and_message_are_exact() {
        assert_eq!(
            cap_hit_line(CapHit { free_bars: 300 }),
            "toolaah-alloc: allotment_bar_cap_hit=1 free_bars=300"
        );
        assert_eq!(NARROW_BY_LOT, "more than 128 free bars, narrow by lot");
    }
}

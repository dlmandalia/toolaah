//! The api §7 working line: the non-member `pending_delivery` line plus the net term at the same
//! level, in checked i64 (1e-4 base unit).

use std::fmt;

use super::report::NetRow;

/// `booked - delivered - netted = pending` for one line, section or grand level.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorkingLine {
    pub booked: i64,
    pub delivered: i64,
    pub netted: i64,
    pub pending: i64,
}

/// A merge would leave the i64 range; never wrapped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetOverflow;

impl fmt::Display for NetOverflow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("working line overflows i64")
    }
}

impl std::error::Error for NetOverflow {}

impl WorkingLine {
    /// `booked`, `delivered` and `pending` are the non-member values of a `pending_delivery` row;
    /// `net` is the [`NetRow`] at the same level, `None` when it has no live-net members. Gives
    /// `booked + nb`, `delivered + nd`, `netted = n` and `pending + alloc`.
    pub fn merge(
        booked: i64,
        delivered: i64,
        pending: i64,
        net: Option<&NetRow>,
    ) -> Result<WorkingLine, NetOverflow> {
        let Some(n) = net else {
            return Ok(WorkingLine {
                booked,
                delivered,
                netted: 0,
                pending,
            });
        };
        Ok(WorkingLine {
            booked: booked.checked_add(n.booked).ok_or(NetOverflow)?,
            delivered: delivered.checked_add(n.delivered).ok_or(NetOverflow)?,
            netted: n.netted,
            pending: pending.checked_add(n.alloc).ok_or(NetOverflow)?,
        })
    }

    /// `booked - delivered - netted == pending`, in checked arithmetic.
    pub fn identity_holds(&self) -> bool {
        self.booked
            .checked_sub(self.delivered)
            .and_then(|x| x.checked_sub(self.netted))
            == Some(self.pending)
    }

    /// `netted` is shown only when it is above 0.
    pub fn netted_shown(&self) -> Option<i64> {
        (self.netted > 0).then_some(self.netted)
    }
}

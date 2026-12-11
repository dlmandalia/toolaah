#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
//! U2.38 M16 DO `-Rn` edit numbering (02-prd FR-99; 07-test-plan GC-05e).
//!
//! When an issued DO is edited, its number is burned and version N+1 gets the next suffix on the
//! same base: `78` -> `78-R1` -> `78-R2`. The suffix always attaches to the base, and the next one
//! is the highest revision ever listed for that base plus one, so no number is handed out twice.
//! Burned numbers stay listed as BURNED and are never removed or reused.
//!
//! [`DoNumberBook`] holds the numbers of one DO series in memory. It is pure: no I/O, no clock and
//! no database. Picking the base from the series is FR-47's job; persisting the book to the
//! `do_number` table (`contracts/sql/0201_do_number.sql`, U2.37) is for the unit that wires M16 to
//! the database. Every error leaves the book unchanged.

use std::collections::BTreeMap;
use std::fmt;

/// A DO number: a base and a revision, printed `78` at revision 0 and `78-Rk` at revision k.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DoNumber {
    base: u64,
    rev: u32,
}

impl DoNumber {
    /// The base number with no suffix.
    pub const fn base(n: u64) -> Self {
        Self { base: n, rev: 0 }
    }

    /// The base number, without the suffix.
    pub const fn base_no(&self) -> u64 {
        self.base
    }

    /// The revision: 0 for the base, k for `-Rk`.
    pub const fn rev(&self) -> u32 {
        self.rev
    }
}

impl fmt::Display for DoNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.rev == 0 {
            write!(f, "{}", self.base)
        } else {
            write!(f, "{}-R{}", self.base, self.rev)
        }
    }
}

/// State of a listed DO number (`ISSUED|BURNED`, `03-hld-channels.md` §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NumberState {
    /// On the live DO version.
    Issued,
    /// Replaced by an edit; never reused.
    Burned,
}

/// Why an issue or edit was refused. The book is unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DoNumberError {
    /// Number reuse attempt: the base is already listed, the edited number is burned, or the
    /// revision would overflow. Maps to `contracts/errors.toml` 2007 `SERIES_CONFLICT` (409).
    SeriesConflict(DoNumber),
    /// The edited number is not listed; only issued DOs are edited.
    NotIssued(DoNumber),
}

impl fmt::Display for DoNumberError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SeriesConflict(n) => {
                write!(f, "SERIES_CONFLICT: DO number {n} already issued or burned")
            }
            Self::NotIssued(n) => write!(f, "DO number {n} is not issued"),
        }
    }
}

impl std::error::Error for DoNumberError {}

/// Every number listed for one DO series, with its state.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct DoNumberBook {
    numbers: BTreeMap<DoNumber, NumberState>,
}

impl DoNumberBook {
    /// An empty book.
    pub fn new() -> Self {
        Self::default()
    }

    /// Records `base` as issued. `SeriesConflict` if any number on that base is already listed.
    pub fn issue(&mut self, base: u64) -> Result<DoNumber, DoNumberError> {
        let n = DoNumber::base(base);
        if self.highest_rev(base).is_some() {
            return Err(DoNumberError::SeriesConflict(n));
        }
        self.numbers.insert(n, NumberState::Issued);
        Ok(n)
    }

    /// Edits the DO carrying `current`: burns it and issues the base with the next suffix.
    /// `SeriesConflict` if `current` is burned or the revision would overflow; `NotIssued` if it
    /// is not listed.
    pub fn edit(&mut self, current: DoNumber) -> Result<DoNumber, DoNumberError> {
        match self.numbers.get(&current) {
            None => return Err(DoNumberError::NotIssued(current)),
            Some(NumberState::Burned) => return Err(DoNumberError::SeriesConflict(current)),
            Some(NumberState::Issued) => {}
        }
        let next = self
            .highest_rev(current.base)
            .and_then(|k| k.checked_add(1))
            .ok_or(DoNumberError::SeriesConflict(current))?;
        let new = DoNumber {
            base: current.base,
            rev: next,
        };
        self.numbers.insert(current, NumberState::Burned);
        self.numbers.insert(new, NumberState::Issued);
        Ok(new)
    }

    /// The state of `n`, or `None` if it was never listed.
    pub fn state(&self, n: DoNumber) -> Option<NumberState> {
        self.numbers.get(&n).copied()
    }

    /// Highest revision ever listed for `base`, burned ones included.
    fn highest_rev(&self, base: u64) -> Option<u32> {
        self.numbers
            .range(
                DoNumber::base(base)..=DoNumber {
                    base,
                    rev: u32::MAX,
                },
            )
            .next_back()
            .map(|(n, _)| n.rev)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_at_max_revision_is_series_conflict_and_writes_nothing() {
        let top = DoNumber {
            base: 78,
            rev: u32::MAX,
        };
        let mut book = DoNumberBook::new();
        book.numbers.insert(top, NumberState::Issued);
        let before = book.clone();
        assert_eq!(book.edit(top), Err(DoNumberError::SeriesConflict(top)));
        assert_eq!(book, before);
    }

    #[test]
    fn next_suffix_skips_past_the_highest_listed_revision() {
        let mut book = DoNumberBook::new();
        let n = book.issue(78).ok();
        let r1 = n.and_then(|n| book.edit(n).ok());
        assert_eq!(r1.map(|r| r.to_string()).as_deref(), Some("78-R1"));
        book.numbers
            .insert(DoNumber { base: 78, rev: 5 }, NumberState::Burned);
        let next = r1.and_then(|r| book.edit(r).ok());
        assert_eq!(next.map(|r| r.to_string()).as_deref(), Some("78-R6"));
    }
}

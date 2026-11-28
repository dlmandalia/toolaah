//! `DigestSource`: the reads the digest pass needs, in the caller's txn (02-prd-channels FR-65).

use async_trait::async_trait;
use toolaah_clock::{IstDate, UtcTime};
use toolaah_ports::{Error, Tx};

/// One FR-65 digest section: how many items, and their references (02-prd-channels FR-65).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Section {
    /// Number of items in the section.
    pub count: u32,
    /// References to the items, in the order the source gives them.
    pub refs: Vec<String>,
}

/// The eight FR-65 sections for one IST day (02-prd-channels FR-65).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DayFigures {
    /// Bookings.
    pub bookings: Section,
    /// Fixes.
    pub fixes: Section,
    /// Allocations.
    pub allocations: Section,
    /// DOs.
    pub dos: Section,
    /// Holds.
    pub holds: Section,
    /// Trades awaiting premium.
    pub awaiting_premium: Section,
    /// Open questions.
    pub open_questions: Section,
    /// UI edits.
    pub ui_edits: Section,
}

/// Read seam for the digest pass; its SQL impl lives with the W2 integrator (03-hld-modules §2 M21).
#[async_trait]
pub trait DigestSource: Send + Sync {
    /// True if a `digest` outbox row already exists for `date` (contracts/sql/0012_outbox.sql).
    async fn digest_queued(&self, tx: &mut Box<dyn Tx>, date: IstDate) -> Result<bool, Error>;
    /// The day's figures from 00:00 IST of `date` up to `as_of` (02-prd-channels FR-65).
    async fn day_figures(
        &self,
        tx: &mut Box<dyn Tx>,
        date: IstDate,
        as_of: UtcTime,
    ) -> Result<DayFigures, Error>;
}

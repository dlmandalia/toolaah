//! U1.48 M21 21:00 IST daily digest pass (02-prd-channels FR-65; 03-hld-modules §2 M21).
//!
//! `run_pass` is one pass of the core-bin `scheduler` worker (04-lld/02-w2-core-bin.md `scheduler`):
//! at or after 21:00 IST it enqueues one `digest` row (contracts/sql/0012_outbox.sql `outbox.kind`)
//! for the LKS Bullion group for that IST date, and returns the next 21:00 IST wake-up. Budget and
//! failure mapping: 04-lld/01-budgets-core.md M21 (`INTERNAL -> retry`). Assumptions:
//! 1. Each section is `{count, refs}` as `DigestSource` supplies it; the pass never recounts or filters.
//! 2. The digest covers the IST date of the pass, from 00:00 IST up to the pass time (`as_of = now`).
//! 3. This unit writes the plain-text `text` with fixed headings; the `Notify` port has no digest method.
//! 4. "Already queued for D" is `DigestSource::digest_queued` in the insert txn; sql/0012 has no sent marker.
//! 5. The caller passes the LKS Bullion group id (site config in W2); an empty id is `VALIDATION`.
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod pass;
mod payload;
mod source;
mod time;

pub use pass::{PassOutcome, run_pass};
pub use payload::{SECTIONS, digest_payload};
pub use source::{DayFigures, DigestSource, Section};

/// Digest hour in IST (02-prd-channels FR-65: "daily 21:00 IST").
pub const DIGEST_HOUR_IST: u32 = 21;
/// Digest minute in IST (02-prd-channels FR-65).
pub const DIGEST_MINUTE_IST: u32 = 0;
/// IST is a fixed UTC+05:30 with no DST (contracts/clock `IstDate`).
pub const IST_OFFSET_MINUTES: u32 = 5 * 60 + 30;

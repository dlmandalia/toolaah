//! U1.42 M19 EOD recon: the day's invoices and DOs against the DB (03-hld-modules §2 M19;
//! 02-prd FR-28; 07-test-plan GC-06).
//!
//! `Eod::eod` reports what the uploaded EOD file and the DB disagree on, one `ReconFlag` per
//! finding: `Missing` (in the DB, not the file), `Extra` (in the file, not the DB), `Altered`
//! (party, qty, date or line count differ) and `ValueDiff` (a line or the total differs).
//!
//! Rs 1 rule: a line or total whose DB and file amounts differ by more than 100 paise is flagged;
//! exactly 100 paise either way is not. The check is `abs_diff` on integer paise, so there are no
//! floats and nothing can overflow.
//!
//! Flow: reject a file over 10 MB (`PAYLOAD_TOO_LARGE`) or an empty one (`VALIDATION`); read it
//! into rows; reject an upload with no rows or a repeated `(kind, number)` (`VALIDATION`); load the
//! DB rows for the upload's day (a repeated DB document is `INTERNAL`); sort both lists in place by
//! kind (invoice first) then number byte-wise; merge them in one pass. Reader and store errors are
//! returned unchanged. Nothing is written.
//!
//! Seams: `UploadReader` turns the file into rows and `DayStore` loads the DB day. `DayStore` is
//! implemented by `pg::PgDayStore` (CR-130, feature `postgres`). `UploadReader` is still
//! unimplemented: the EOD file layout is not pinned, so the reader is a constructor argument
//! (evidence/CR-130/defects.md). `nightly` (FR-81) is in `nightly` (U1.43), and the joint
//! `impl Recon` that delegates to `Eod::eod` is `service::ReconService`.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod check;
mod rows;
mod seam;

pub use check::Eod;
pub use rows::{DocKind, EodRow, EodUpload};
pub use seam::{DayStore, UploadReader};

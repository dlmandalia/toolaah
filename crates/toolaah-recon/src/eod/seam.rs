//! The two read-only seams `Eod` runs through. `pg::PgDayStore` implements the store (CR-130); no
//! reader exists yet (evidence/CR-130/defects.md).

use async_trait::async_trait;
use toolaah_ports::{Error, IstDate};

use super::rows::{EodRow, EodUpload};

/// Turns the uploaded EOD file into rows. Still unimplemented: the EOD file layout is not pinned
/// (evidence/CR-130/defects.md).
pub trait UploadReader: Send + Sync {
    /// Parses `file`; a file it cannot read is `VALIDATION`.
    fn read(&self, file: &[u8]) -> Result<EodUpload, Error>;
}

/// Reads the invoices and DOs the DB holds (`pg::PgDayStore` runs the SQL).
#[async_trait]
pub trait DayStore: Send + Sync {
    /// Every invoice and DO for `day`, in any order, each `(kind, number)` once.
    async fn day_rows(&self, day: IstDate) -> Result<Vec<EodRow>, Error>;
}

//! The two read-only seams `Eod` runs through; U1.72 implements the reader, U2.07 the store.

use async_trait::async_trait;
use toolaah_ports::{Error, IstDate};

use super::rows::{EodRow, EodUpload};

/// Turns the uploaded EOD file into rows (U1.72 reads PDF and xlsx).
pub trait UploadReader: Send + Sync {
    /// Parses `file`; a file it cannot read is `VALIDATION`.
    fn read(&self, file: &[u8]) -> Result<EodUpload, Error>;
}

/// Reads the invoices and DOs the DB holds (U2.07 runs the SQL).
#[async_trait]
pub trait DayStore: Send + Sync {
    /// Every invoice and DO for `day`, in any order, each `(kind, number)` once.
    async fn day_rows(&self, day: IstDate) -> Result<Vec<EodRow>, Error>;
}

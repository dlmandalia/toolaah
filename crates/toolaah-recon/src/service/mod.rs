//! CR-130 M19 `ReconService`: the one type that implements the `toolaah_ports::Recon` port
//! (03-hld-modules §2 M19; evidence/U2.07/defects.md row 1).
//!
//! `Recon::eod` is [`Eod::eod`](crate::eod::Eod::eod) and `Recon::nightly` is
//! [`Nightly::nightly`](crate::nightly::Nightly::nightly); results and errors pass through
//! unchanged. The service holds both checks over its constructor dependencies, so it is built with
//! fakes in tests and with `pg::PgDayStore` / `pg::PgNightlyStore` (`ReconService::with_pg`, feature
//! `postgres`) in prod. No `UploadReader` exists yet, so the reader is always a constructor
//! argument (evidence/CR-130/defects.md).
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

use std::sync::Arc;

use async_trait::async_trait;
use toolaah_ports::{Error, Recon, ReconFlag, Sheet, WriteCtx};

use crate::eod::{DayStore, Eod, UploadReader};
use crate::nightly::{Nightly, NightlyStore};

/// The M19 port over an EOD file reader, a DB day store and a nightly store.
pub struct ReconService<R: UploadReader, D: DayStore, N: NightlyStore> {
    eod: Eod<R, D>,
    nightly: Nightly<N>,
}

impl<R: UploadReader, D: DayStore, N: NightlyStore> ReconService<R, D, N> {
    /// Builds `Eod` over `reader` and `day_store`, and `Nightly` over `nightly_store` and `sheet`.
    pub fn new(reader: R, day_store: D, nightly_store: N, sheet: Arc<dyn Sheet>) -> Self {
        ReconService {
            eod: Eod::new(reader, day_store),
            nightly: Nightly::new(nightly_store, sheet),
        }
    }
}

#[async_trait]
impl<R: UploadReader, D: DayStore, N: NightlyStore> Recon for ReconService<R, D, N> {
    async fn eod(&self, ctx: &WriteCtx, file: Vec<u8>) -> Result<Vec<ReconFlag>, Error> {
        self.eod.eod(ctx, file).await
    }

    async fn nightly(&self) -> Result<Vec<ReconFlag>, Error> {
        self.nightly.nightly().await
    }
}

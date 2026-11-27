#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::arithmetic_side_effects
)]
// The port `Error` is >= 256 bytes by design (04-lld/00-error-codes §1).
#![allow(clippy::result_large_err)]
//! U1.67 M27 mirror: one-way core -> sheet push and the go-live bot switch-off
//! (03-hld-modules §2 M27; FR-106, FR-66).
//!
//! The core is the sheet's one writer and the sheet is a read-only mirror fed by the outbox
//! worker (03-hld §1 item 1). All sheet I/O goes through the [`SheetApi`] seam.
//!
//! # Payload (provisional)
//! The outbox `sheet_mirror` payload is JSON of this shape, with unknown fields rejected:
//!
//! ```json
//! {"tab": "<name>", "rows": [{"id": "<record id>", "cells": ["...", "..."]}]}
//! ```
//!
//! This shape is provisional until a contracts CR (M00) fixes `sheet_mirror`.
//!
//! # Mirror sequence
//! 1. Parse and validate the whole payload: JSON, shape, non-blank `tab`, non-empty and unique
//!    `id`s. Any failure is `VALIDATION` with a `FieldErr` per failing path and zero sheet calls.
//! 2. List access. Every principal other than the core with `Edit` drops to `Read` (FR-106); the
//!    core gets `Edit` if it lacks it.
//! 3. Upsert the rows in order, in batches of at most [`MAX_BATCH_ROWS`]; zero rows, no write.
//!
//! Cell values are never read back. Any seam error is `INTERNAL` (outbox retry) and stops the
//! operation at once; a failed access listing leaves zero writes and zero access changes. Earlier
//! batches of a failed push stay written; upserts are idempotent, so the retry converges.

mod payload;
mod seam;

pub use seam::{Access, Principal, Row, SheetApi, SheetError};

use toolaah_ports::{Error, ErrorCode};

/// Most rows per `write_rows` call (04-lld/01-budgets-edge row M27).
pub const MAX_BATCH_ROWS: usize = 500;

/// The M27 mirror over a sheet seam, acting as the core principal (03-hld-modules §2 M27).
pub struct Mirror<S> {
    sheet: S,
    core: Principal,
}

impl<S: SheetApi> Mirror<S> {
    /// A mirror that writes through `sheet` as `core` (03-hld §1 item 1).
    pub fn new(sheet: S, core: Principal) -> Mirror<S> {
        Mirror { sheet, core }
    }

    /// Mirrors one outbox `sheet_mirror` payload; same shape as `toolaah_ports::Sheet::mirror`
    /// (03-hld-modules §2 M27; FR-106).
    pub async fn mirror(&self, payload: String) -> Result<(), Error> {
        let payload = payload::parse(&payload)?;

        let access = self.sheet.list_access().await.map_err(internal)?;
        let mut core_has_edit = false;
        for (who, level) in &access {
            if *who == self.core {
                core_has_edit = *level == Access::Edit;
            } else if *level == Access::Edit {
                self.sheet
                    .set_access(who, Access::Read)
                    .await
                    .map_err(internal)?;
            }
        }
        if !core_has_edit {
            self.sheet
                .set_access(&self.core, Access::Edit)
                .await
                .map_err(internal)?;
        }

        for batch in payload.rows.chunks(MAX_BATCH_ROWS) {
            self.sheet
                .write_rows(&payload.tab, batch)
                .await
                .map_err(internal)?;
        }
        Ok(())
    }

    /// Go-live switch-off: every bot with `Edit` drops to `Read`, leaving the core sole writer;
    /// people and the core are untouched. Safe to run again (FR-66).
    pub async fn switch_off_bots(&self) -> Result<(), Error> {
        let access = self.sheet.list_access().await.map_err(internal)?;
        for (who, level) in &access {
            if matches!(who, Principal::Bot(_)) && *level == Access::Edit {
                self.sheet
                    .set_access(who, Access::Read)
                    .await
                    .map_err(internal)?;
            }
        }
        Ok(())
    }
}

// Seam errors carry no cell contents; the outbox retries INTERNAL (04-lld/01-budgets-edge M27).
fn internal(e: SheetError) -> Error {
    Error::new(ErrorCode::Internal, format!("{e}; outbox retry"))
}

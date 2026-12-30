#![cfg(feature = "postgres")]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::todo,
    clippy::unimplemented,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects
)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]
//! CR-131 M27 Postgres store (issue #805), so `Rollback<PgCoreEvents, _>` can back the
//! `SheetService` port impl.
//!
//! [`PgCoreEvents`] implements `rollback::CoreEvents` over `contracts/sql/0010_event_ledger.sql`
//! `event`. It returns every event row, with no filter on `object_type` or `action` (the trait:
//! "every event the core holds that the sheet should show").
//!
//! **SQL.** One `&'static str` `SELECT` on `event`, ordered by `seq` ascending. It has no bound
//! values (the `ctx` argument is not used by the query). No SQL text is built at run time.
//!
//! **Reads.** The statement runs on the pool with no explicit transaction; a single statement
//! reads one snapshot and takes no row locks. The store never writes and takes no lock.
//!
//! **Rollback cell layout (provisional).** Each row becomes `RollbackEvent { seq, cells }` with
//! these 12 text cells, all produced by the SQL; a NULL becomes the empty string:
//!
//! | #  | cell           | text                                                        |
//! |----|----------------|-------------------------------------------------------------|
//! | 1  | `seq`          | `seq::text`                                                 |
//! | 2  | `at`           | UTC `YYYY-MM-DDTHH:MI:SS.ffffffZ`, whatever the session zone |
//! | 3  | `actor`        | as stored                                                   |
//! | 4  | `source`       | as stored (`wa`, `ui` or `system`)                          |
//! | 5  | `action`       | as stored                                                   |
//! | 6  | `object_type`  | as stored                                                   |
//! | 7  | `object_id`    | as stored                                                   |
//! | 8  | `version`      | `version::text`                                             |
//! | 9  | `msg_id`       | as stored, or empty                                         |
//! | 10 | `reverses_seq` | `reverses_seq::text`, or empty                              |
//! | 11 | `before`       | `before::text` (jsonb text), or empty                       |
//! | 12 | `after`        | `after::text` (jsonb text), or empty                        |
//!
//! `prev_hash`, `hash`, `parse`, `unit_snapshot` and `asset_sha256` are not read. This layout is
//! provisional until an M00 CR fixes the rollback sheet layout, as the mirror payload is.
//!
//! **Errors.** Every sqlx error becomes a `rollback::SeamError` with a fixed detail: a pool
//! timeout is `"db: pool timed out"`, anything else `"db: query failed"`. The detail never holds a
//! sqlx message, SQL text, a cell value or a connection string. `Rollback` turns it into `INTERNAL`.
//!
//! **Not built.** The sheet-side seams (`mirror::SheetApi`, `import::SheetSource`,
//! `shadow_diff::SheetReader`, `rollback::SheetMaster`), `shadow_diff::SystemReader`,
//! `shadow_diff::ShadowLog` and `import::ImportStore` have no store here, and core-bin does not
//! fill the `Sheet` slot yet. Each gap is a row in `evidence/CR-131/defects.md`. The sheet import
//! itself is the CR-208 `sheet_import` binary (`sheet_import` module), which writes through its
//! own `PgTx` and `contracts/sql/0232_sheet_import.sql` rather than an `ImportStore`.

mod error;
mod store;

pub use store::PgCoreEvents;

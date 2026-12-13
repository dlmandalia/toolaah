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
//! CR-130 M19 Postgres stores (issue #804; evidence/U2.07/defects.md row 1), so the M19 port can
//! run over `Deps.db`: [`PgDayStore`] implements `eod::DayStore`, [`PgNightlyStore`] implements
//! `nightly::NightlyStore`, and [`ReconService::with_pg`] (alias [`PgRecon`]) builds the
//! `ReconService` over both. The EOD file reader is a constructor argument: no `UploadReader`
//! exists (evidence/CR-130/defects.md).
//!
//! **SQL.** Every statement is a `&'static str` with `$n` placeholders and bound values; no SQL
//! text is built at run time. Dates cross as `YYYY-MM-DD` text (`$n::date`,
//! `to_char(…, 'YYYY-MM-DD')`), as in `toolaah-alloc` `pg/row.rs`. Sums are cast to `bigint` in SQL.
//!
//! **Read-only.** No statement inserts, updates, deletes or locks rows. `day_rows` runs its two
//! reads in one `BEGIN READ ONLY ISOLATION LEVEL REPEATABLE READ` txn, so they see one snapshot.
//! `lots_after` and `excess_after` are one statement each and run on the pool.
//!
//! **`day_rows(day)`** (R5). Each `(kind, number)` once, `lines` always empty:
//! - Invoice: every `invoice` with `is_current` and `document_date = day`. `number` =
//!   `invoice_no`, `party` = `party.display_name` of `party_id`, `date` = `document_date`, `qty` =
//!   sum of its `invoice_bar.weight_e4` (0 with no bars), `total` = `payload ->> 'net_paise'` as
//!   `i64` (missing or not an integer is `INTERNAL`; the rule of `toolaah-do` `pg/facts.rs`).
//! - DO: every `doc` with `kind = 'DO'` and a `number` whose current version (`ver =
//!   current_ver`) is `ISSUED` or `SENT` and was created on `day` in `Asia/Kolkata`. `date` is that
//!   IST date (`doc.delivery_date` is not written for DOs). `party`, `qty` and `total` come from
//!   its live linked invoice (`is_current AND do_id = doc.id`, at most one by 0221), mapped as
//!   above; with none they are `""`, 0 and 0.
//!
//! **`lots_after` / `excess_after`** (R6). Keyset pages strictly after the cursor, ascending, at
//! most `limit` rows.
//! - Lots: one row per distinct `bar.lot`, ordered `COLLATE "C"`, with `count(*)`, `sum(weight)`,
//!   `min(seq)` and `max(seq)`. `recorded_count` / `recorded_weight` mirror the bar figures, since
//!   `receipt` has no recorded count or weight, so only the seq 1..n rule can fail. Lots come only
//!   from `bar`: `receipt` has no `lot`, so a received lot with no bars is not listed.
//! - Excess: the full outer join on `(legal_entity_id, commodity_id)` of the `excess_entry`
//!   balance (reversals included) and the live-allocation excess, `sum(bar.weight -
//!   coalesce(allocation.package_qty, 0))` over states other than `REVERSED` and `PREVIEW`, keyed by
//!   the trade counterparty's `party.legal_entity_id` and `bar.commodity_id` (the alloc commit
//!   writer's rule). A missing side is 0.
//!
//! **Errors** (04-lld/00-error-codes.md): pool timeout and `55P03` are `BUSY`; anything else is
//! `INTERNAL` "db: query failed". A bar count over `u32` and a bad `net_paise` are `INTERNAL`.
//! Details are fixed text, never a sqlx message, SQL or bound value.
//!
//! Open gaps (no `UploadReader`, no receipt recorded figures, no `receipt.lot`, no per-line
//! invoice amounts, DO figures only through the linked invoice, not wired into core-bin) are rows
//! in `evidence/CR-130/defects.md`.

mod day;
mod error;
mod nightly;
mod row;

use std::sync::Arc;

use sqlx::PgPool;
use toolaah_ports::Sheet;

pub use day::PgDayStore;
pub use nightly::PgNightlyStore;

use crate::eod::UploadReader;
use crate::service::ReconService;

/// The M19 port over Postgres and an EOD file reader `R`.
pub type PgRecon<R> = ReconService<R, PgDayStore, PgNightlyStore>;

impl<R: UploadReader> ReconService<R, PgDayStore, PgNightlyStore> {
    /// `ReconService` with `PgDayStore` and `PgNightlyStore` over `pool`, `sheet` for the mirror
    /// check and `reader` for the EOD file.
    pub fn with_pg(pool: PgPool, sheet: Arc<dyn Sheet>, reader: R) -> Self {
        ReconService::new(
            reader,
            PgDayStore::new(pool.clone()),
            PgNightlyStore::new(pool),
            sheet,
        )
    }
}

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
//! U2.00f M16 Postgres stores and the one `impl DoService` (03-hld-modules §2 M16; issue #503).
//!
//! [`PgDoStore`] implements `issue::DoStore`, [`PgApproveStore`] implements
//! `approve::ApproveStore` and [`PgDoFactsLookup`] implements `checks::DoFactsLookup`, over the
//! existing tables of `contracts/sql` (0003 trade/bar/allocation, 0004 doc/doc_version/asset/series,
//! 0201 do_number). [`PgDoService`] joins `DoChecks`, `DoIssuer` and `DoApprove` over them and adds
//! no rule of its own.
//!
//! **SQL.** Every statement is a `&'static str` with `$n` placeholders and bound values; trade ids
//! go in as one `bigint[]` (`= ANY($1)`). No SQL text is built at run time.
//!
//! **Transactions and locks** (04-lld/00-contracts-db-ledger.md §3, `contracts/sql/lock_order.txt`:
//! `… -> doc -> doc_version -> series -> …`; `do_number` is locked after `series`, as `note_number`
//! after `note`). Each `DoStore` write is one READ COMMITTED txn that first sets `lock_timeout` to
//! 1 s (R2-3); it commits only on success, and an error drops it, so nothing is written.
//! - `insert_do`: the snapshot is written first as a one-chunk COMPLETE `asset` in its own committed
//!   txn (04-lld/00-contracts-db-domain.md §4: assets before the doc txn; doc rows reference only a
//!   COMPLETE sha). Then the doc txn: insert `doc`, insert `doc_version` v1 `ISSUED`, insert and lock
//!   the `series` row, insert `do_number` `ISSUED`.
//! - `reissue_do`: lock `doc` `FOR UPDATE`, lock the current `doc_version` `FOR UPDATE`, mark it
//!   `SUPERSEDED`, insert vN+1 `ISSUED`, lock the `series` row, burn the old `do_number`, insert the
//!   new one, then update the already-locked `doc` row (number, current_ver, version).
//! - `PgApproveStore` runs in the caller's `Tx` only: `doc` `FOR UPDATE`, then the current
//!   `doc_version` `FOR UPDATE`, then the two updates. It never begins, commits or rolls back.
//! - Reads (`trade_terms`, `number_state`, `current_do`, `issued_do_for_trade`, `facts`) take no row
//!   locks.
//!
//! **Series rule** (04-lld/05-delta-v027-notes.md §4, D-631; 05-delta-v027-budgets.md M16 `-Rn`).
//! Main has no DO-to-invoice link, so the issuer is the Settings `default_issuer` (a JSON integer
//! or numeric string, > 0, read as `toolaah_notes::note::resolve_issuer` reads it); unset or
//! unparsable is `VALIDATION`. The FY is `YY-YY` of the Clock's `today_ist` (FY starts 1 April). The
//! series row is `(issuer, 'DO', fy)`: writes create it with `INSERT … ON CONFLICT DO NOTHING` then
//! lock it with `SELECT … FOR UPDATE`; reads only select it. DO numbers live in `do_number (n, rev)`;
//! `series.next_no` is never read or changed. A number string maps to `(n, rev)` only as `<n>` or
//! `<n>-R<k>` (no leading zero, `n` a positive `int`, `k >= 1` a `smallint`); anything else is
//! `VALIDATION` with no write. No method deletes a `do_number` row, un-burns one or reuses an
//! `(n, rev)`.
//!
//! **Fail closed on missing contracts.** `invoice_no` is always `None` and `facts` has no invoice
//! and no collectors, so `pack` and `checks` return `BLOCKED_DO` on main. Main has no trade issuer
//! or logistics firm column, so every trade carries [`TRADE_ISSUER_SENTINEL`] and
//! [`LOGISTICS_FIRM_SENTINEL`] (both id 0), and the allotment amount is 0; with no invoice these are
//! never the deciding check. Each gap is a row in `evidence/U2.00f/defects.md`.
//!
//! **Errors** (04-lld/00-error-codes.md; same map as `toolaah-db`'s `db/error.rs`): pool timeout and
//! `55P03` are `BUSY`, `40001`/`40P01` are `RETRY_EXHAUSTED` (no retry here), `23505` on the
//! `do_number (series_id, n, rev)` unique is `SERIES_CONFLICT`, `23503` on `doc.vault_id` is
//! `NOT_FOUND`, and anything else is `INTERNAL`. Details are fixed text, never a sqlx message, SQL,
//! constraint detail or bound value.

mod approve;
mod error;
mod facts;
mod series;
mod service;
mod store;

pub use approve::PgApproveStore;
pub use facts::{LOGISTICS_FIRM_SENTINEL, PgDoFactsLookup, TRADE_ISSUER_SENTINEL};
pub use service::PgDoService;
pub use store::PgDoStore;

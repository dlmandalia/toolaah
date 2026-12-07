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
//! 0201 do_number, 0206/0215/0221 invoice/invoice_line/invoice_bar, 0222 do_collector).
//! [`PgDoService`] joins `DoChecks`, `DoIssuer` and `DoApprove` over them and adds no rule of its own.
//!
//! **SQL.** Every statement is a `&'static str` with `$n` placeholders and bound values; trade ids
//! go in as one `bigint[]` (`= ANY($1)`). No SQL text is built at run time.
//!
//! **Transactions and locks** (04-lld/00-contracts-db-ledger.md §3, `contracts/sql/lock_order.txt`:
//! `… trade -> … -> doc -> doc_version -> invoice -> … -> series -> …`; `do_number` is locked after
//! `series`, as `note_number` after `note`). Each `DoStore` write is one READ COMMITTED txn that
//! first sets `lock_timeout` to 1 s (R2-3); it commits only on success, and an error drops it, so
//! nothing is written.
//! - `insert_do` (pack; CR-082, F8 per ADR-024 amended 07-12 06:45): the snapshot is written first
//!   as a one-chunk COMPLETE `asset` in its own committed txn (04-lld/00-contracts-db-domain.md §4:
//!   assets before the doc txn; doc rows reference only a COMPLETE sha). Then the doc txn, in
//!   [`PACK_LOCK_SEQUENCE`] order: `trade FOR UPDATE` (one statement, `ORDER BY id`, never
//!   `FOR SHARE`), insert `doc`, insert `doc_version` v1 `ISSUED`, the invoice step (resolve the
//!   trades to one current invoice, lock it `FOR UPDATE`, re-resolve under the lock and require
//!   the same id, the snapshot's `invoice_no` and no other DO on it), insert and lock the `series`
//!   row, insert `do_number` `ISSUED`, then the stamp `UPDATE invoice SET do_id` on the locked row
//!   (`do_id IS NULL OR do_id = $doc`; 0 rows is the conflict). Last, when `NewDo.collector` is
//!   set, one `do_collector` row (CR-086: the letter's name, the 4 digits, `letter_ref`); it locks
//!   only its own new row and the `doc` row this txn created, so it is not in
//!   [`PACK_LOCK_SEQUENCE`]. Pack touches no `allocation`, `delivery_net` or `excess_entry` row, so
//!   those slots are skipped.
//! - `reissue_do`: lock `doc` `FOR UPDATE`, lock the current `doc_version` `FOR UPDATE`, mark it
//!   `SUPERSEDED`, insert vN+1 `ISSUED`, lock the `series` row, burn the old `do_number`, insert the
//!   new one, then update the already-locked `doc` row (number, current_ver, version).
//! - `PgApproveStore` runs in the caller's `Tx` only: `doc` `FOR UPDATE`, then the current
//!   `doc_version` `FOR UPDATE`, then the two updates. It never begins, commits or rolls back.
//! - `reissue_do` never reads or writes `invoice` or `do_collector`: `-Rk` keeps the `doc` id, so it
//!   never relinks and the collector row stays.
//! - Reads (`trade_terms`, `invoice_no`, `number_state`, `current_do`, `issued_do_for_trade`,
//!   `facts`, `collector`) take no row locks. `collector` returns the DO's `issue::DoCollector`, shown
//!   only as the name, `****` and the last 4.
//!
//! **Invoice link** (CR-082). One static resolver serves `invoice_no`, `facts` and `insert_do`: the
//! current invoices by `invoice.booking_id` or `invoice_line.trade_id` in the trade ids. Exactly one
//! covering every trade is linked; none or partial is `BLOCKED_DO` `invoice_unlinked`; two or more
//! is `BLOCKED_DO` `invoice_ambiguous`. `invoice_no` returns the linked number (an error carries the
//! reason in `fields[].rule`); `facts` gives rule 6 no invoice when unlinked, and otherwise the
//! number, the `invoice_bar` rows mapped to allotted bars by exact `bar_no` and weight (no single
//! match is bar id 0, so rule 7 blocks), their weight sum and `payload.net_paise`.
//!
//! **Conflict alert.** An invoice already linked to another DO (in `invoice_no`, in the pack invoice
//! step, a 0-row stamp, or `23505` on `uq_inv_live_do`) returns the conflict error after one new
//! txn through the `Db` port, written once the pack txn is rolled back (or before any write in
//! `invoice_no`): one LKS group `outbox` row (`OUTBOX_NOTIFY_LKS`, copied from toolaah-docs) and one
//! `do_invoice_conflict` event through `Ledger::append`. No supplier send.
//!
//! **Series rule** (04-lld/05-delta-v027-notes.md §4, D-631; 05-delta-v027-budgets.md M16 `-Rn`).
//! Main has no trade issuer column, so the issuer is the Settings `default_issuer` (a JSON integer
//! or numeric string, > 0, read as `toolaah_notes::note::resolve_issuer` reads it); unset or
//! unparsable is `VALIDATION`. The FY is `YY-YY` of the Clock's `today_ist` (FY starts 1 April). The
//! series row is `(issuer, 'DO', fy)`: writes create it with `INSERT … ON CONFLICT DO NOTHING` then
//! lock it with `SELECT … FOR UPDATE`; reads only select it. DO numbers live in `do_number (n, rev)`;
//! `series.next_no` is never read or changed. A number string maps to `(n, rev)` only as `<n>` or
//! `<n>-R<k>` (no leading zero, `n` a positive `int`, `k >= 1` a `smallint`); anything else is
//! `VALIDATION` with no write. No method deletes a `do_number` row, un-burns one or reuses an
//! `(n, rev)`.
//!
//! **Sentinels.** The invoice link is real (above). `facts` returns no collectors: `checks` takes
//! both from the request (CR-086). Main has no trade issuer or logistics firm column,
//! so every trade carries [`TRADE_ISSUER_SENTINEL`] and [`LOGISTICS_FIRM_SENTINEL`] (both id 0), and
//! the allotment amount is 0, so rule 8 blocks any invoice with a non-zero `net_paise`. Each gap is
//! a row in `evidence/U2.00f/defects.md` or `evidence/CR-082/defects.md`.
//!
//! **Errors** (04-lld/00-error-codes.md; same map as `toolaah-db`'s `db/error.rs`): pool timeout and
//! `55P03` are `BUSY`, `40001`/`40P01` are `RETRY_EXHAUSTED` (no retry here), `23505` on the
//! `do_number (series_id, n, rev)` unique is `SERIES_CONFLICT`, `23505` on `uq_inv_live_do` is the
//! link conflict, `23503` on `doc.vault_id` is `NOT_FOUND`, and anything else is `INTERNAL`. The
//! link conflict should be 2019 `INVOICE_STATE`, which `ErrorCode` lacks: it is `SERIES_CONFLICT`
//! (409) with detail `INVOICE_STATE: …` and rule `do_invoice_conflict`, set in one function
//! (evidence/CR-082/defects.md (a)). Details are fixed text, never a sqlx message, SQL, constraint
//! detail or bound value.

mod approve;
mod error;
mod facts;
mod link;
mod series;
mod service;
mod store;

pub use approve::PgApproveStore;
pub use error::{DO_INVOICE_CONFLICT, INVOICE_AMBIGUOUS};
pub use facts::{LOGISTICS_FIRM_SENTINEL, PgDoFactsLookup, TRADE_ISSUER_SENTINEL};
pub use link::{
    DO_NUMBER_INSERT_SQL, DOC_INSERT_SQL, DOC_VERSION_INSERT_SQL, INVOICE_LOCK_SQL,
    INVOICE_STAMP_SQL, OUTBOX_NOTIFY_LKS, PACK_LOCK_SEQUENCE, RESOLVE_SQL, TRADE_LOCK_SQL,
};
pub use series::{SERIES_INSERT_SQL, SERIES_LOCK_SQL};
pub use service::PgDoService;
pub use store::PgDoStore;

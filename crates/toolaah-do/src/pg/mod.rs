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
//! [`PgDoStore`] implements `issue::DoStore` (its pack txn is [`PgPack`]), [`PgApproveStore`] implements
//! `approve::ApproveStore` and [`PgDoFactsLookup`] implements `checks::DoFactsLookup`, over the
//! existing tables of `contracts/sql` (0003 trade/bar/allocation, 0004 doc/doc_version/asset/series,
//! 0201 do_number, 0206/0215/0221 invoice/invoice_line/invoice_bar, 0222 do_collector).
//! [`PgDoService`] joins `DoChecks`, `DoIssuer` and `DoApprove` over them and adds no rule of its own.
//!
//! **SQL.** Every statement is a `&'static str` with `$n` placeholders and bound values; trade ids
//! go in as one `bigint[]` (`= ANY($1)`). No SQL text is built at run time.
//!
//! **Transactions and locks** (04-lld/00-contracts-db-ledger.md §3, `contracts/sql/lock_order.txt`:
//! `… trade -> … -> doc -> doc_version -> invoice -> … -> series -> do_number -> …`; `do_number` is
//! a `lock_order.txt` entry right after `series` (CR-095)). Each `DoStore` write is one READ
//! COMMITTED txn that first sets `lock_timeout` to 1 s (R2-3); it commits only on success, and an
//! error drops it, so nothing is written. The DO target of the `toolaah-outbox` path-aware
//! lock-order lint (`tests/booking_post/lint_lock_order.rs`) checks `pack` and `reissue_do` in
//! `store.rs` against `lock_order.txt`.
//! - Pack (CR-094, ADR-030; CR-082, F8 per ADR-024 amended 07-12 06:45) is one txn, [`PgPack`],
//!   opened by `open_pack`. In order:
//!   1. `trade FOR UPDATE` on the distinct trade ids (one statement, `ORDER BY id`, never
//!      `FOR SHARE`), before any read.
//!   2. On that txn, as plain `SELECT`s with no `FOR UPDATE` / `FOR SHARE`: the rule 1-9 facts
//!      (the same queries `facts` runs for the preview), then, after `DoIssuer::pack` has set the
//!      collectors from the request and `checks::evaluate` has passed, the replay read (CR-095:
//!      resolve the trades, the linked invoice's `do_id`, and that DO's current version when it is
//!      a `DO`, `ISSUED` or `SENT`, and its snapshot's trade ids equal the pack's), then the linked
//!      invoice number, every trade's terms and the number state. A replay hit returns that
//!      `DocRef` and drops the txn: no asset, no doc row, no `do_number`, no event, no alert. A
//!      failing rule returns its `BLOCKED_DO` and the txn is dropped: no row of any kind is
//!      written. A warning does not block.
//!   3. `PackTxn::insert`: the series issuer is read from the linked invoice (plain reads, CR-103;
//!      unlinked or ambiguous returns its `BLOCKED_DO` with nothing written). Then the snapshot,
//!      built from those in-txn reads, is written as a one-chunk COMPLETE `asset` in its own
//!      committed txn on a second pool connection, after the checks and before any doc row
//!      (04-lld/00-contracts-db-domain.md §4: assets in their own txn, no `ledger_head`, doc rows
//!      reference only a COMPLETE sha; `asset` is not in `lock_order.txt`). So a blocked pack
//!      writes no asset. If a later step fails (invoice conflict, series conflict, lock timeout)
//!      the committed asset stays unreferenced, as before, for the nightly GC of 04-lld §4.
//!      Holding two connections means pool exhaustion is `BUSY`.
//!   4. The doc writes, in [`PACK_LOCK_SEQUENCE`] order after the trade lock: insert `doc`, insert
//!      `doc_version` v1 `ISSUED`, the invoice step (resolve the trades to one current invoice,
//!      lock it `FOR UPDATE`, re-resolve under the lock and require the same id, the snapshot's
//!      `invoice_no` and no DO on it yet), insert and lock the `series` row, insert `do_number`
//!      `ISSUED`, then the stamp `UPDATE invoice SET do_id` on the locked row (`do_id IS NULL`;
//!      0 rows is the conflict). Then, when `NewDo.collector` is set, one `do_collector` row
//!      (CR-086: the letter's name, the 4 digits, `letter_ref`); it locks only its own new row and
//!      the `doc` row this txn created, so it is not in [`PACK_LOCK_SEQUENCE`]. Pack touches no
//!      `allocation`, `delivery_net` or `excess_entry` row, so those slots are skipped.
//!   5. Last, one `do_packed` event (`DO_PACKED`) through `Ledger::append` on the same txn, then
//!      commit: `ledger_head` is the last lock.
//! - `insert_do` is the bare write of step 3-4 in its own txn after the trade lock: no checks and no
//!   event. `DoIssuer::pack` does not call it.
//! - `reissue_do`: lock `doc` `FOR UPDATE`, lock the current `doc_version` `FOR UPDATE`, read (plain)
//!   the series of its `ISSUED` `do_number` (none is `SERIES_CONFLICT`), mark it `SUPERSEDED`, insert
//!   vN+1 `ISSUED`, lock that `series` row by id (`SERIES_LOCK_BY_ID_SQL`), burn the old
//!   `do_number`, insert the new one in the same series, then update the already-locked `doc` row
//!   (number, current_ver, version), then one `do_reissued` event (`DO_REISSUED`) through
//!   `Ledger::append` on the same txn, then commit. It does not re-run the checks.
//! - **Ledger events** (CR-094). Both events are `object_type` `doc`, `object_id` the doc id,
//!   `version` the new doc version (1 for pack), with `actor`, `source` and `msg_id` from the
//!   `WriteCtx`. `after` is a JSON object built in static SQL like the conflict alert's:
//!   `do_packed` `{kind, doc_id, number, invoice_id, trade_ids}`, `do_reissued`
//!   `{kind, doc_id, number, burned}`. The open sqlx txn is wrapped as a port `Tx` (`LedgerTx`, the
//!   pattern of toolaah-trade's), so the append commits or rolls back with the DO writes: a failed
//!   write leaves no event.
//! - `PgApproveStore` runs in the caller's `Tx` only: `doc` `FOR UPDATE`, then the current
//!   `doc_version` `FOR UPDATE`, then the two updates. It never begins, commits or rolls back.
//! - `reissue_do` never reads or writes `invoice` or `do_collector`: `-Rk` keeps the `doc` id, so it
//!   never relinks and the collector row stays.
//! - Reads (`trade_terms`, `invoice_no`, `number_state`, `current_do`, `issued_do_for_trade`,
//!   `facts`, `collector`, and the same reads and `replay` on [`PgPack`]) take no row locks.
//!   `collector` returns the DO's `issue::DoCollector`, shown only as the name, `****` and the
//!   last 4.
//!
//! **Invoice link** (CR-082). One static resolver serves `invoice_no`, `facts`, `replay` and the
//! pack writes: the current invoices by `invoice.booking_id` or `invoice_line.trade_id` in the
//! trade ids. Exactly one covering every trade is linked; none or partial is `BLOCKED_DO`
//! `invoice_unlinked`; two or more is `BLOCKED_DO` `invoice_ambiguous`. `invoice_no` returns the
//! linked number (an error carries the reason in `fields[].rule`); `facts` gives rule 6 no invoice
//! when unlinked, and otherwise the number, the `invoice_bar` rows mapped to allotted bars by exact
//! `bar_no` and weight (no single match is bar id 0, so rule 7 blocks), their weight sum and
//! `payload.net_paise`.
//!
//! **Conflict alert.** An invoice already linked to another DO (in `invoice_no` when the replay read
//! found no match, in the pack invoice step, a 0-row stamp, or `23505` on `uq_inv_live_do`)
//! returns the 2019 `INVOICE_STATE` conflict error after one new txn through the `Db` port, written
//! once the pack txn is rolled back (also when [`PgPack`]'s in-txn `invoice_no` finds the link,
//! before any write; `DoStore::invoice_no` has no txn): one LKS group `outbox` row
//! (`OUTBOX_NOTIFY_LKS`, copied from toolaah-docs) and one `do_invoice_conflict` event through
//! `Ledger::append`. No supplier send. A replay hit writes neither.
//!
//! **Series rule** (CR-103, ADR-031 §1; 05-delta-v027-budgets.md M16 `-Rn`). The issuer is the
//! `issuer_id` of the one current invoice the DO's trades resolve to, read with plain reads on the
//! pack txn after the trade lock and before the `doc` insert (`invoice.issuer_id` is immutable and
//! the locked invoice must have the same id, so it is the locked row's issuer); `doc.issuer_id` is
//! that issuer. The FY is the pack day's: `YYYY-YY` (`2026-27`) of the Clock's `today_ist`, the FY
//! starting 1 April (a crate-local copy of `toolaah_docs::invoice::txn::fy_label`). The invoice's own
//! `fy` and date are not read, and Settings `default_issuer` is not read at all. The series row is
//! `(issuer, 'DO', fy)`: pack creates it with `INSERT … ON CONFLICT DO NOTHING` then locks it with
//! `SELECT … FOR UPDATE`; the pack's number-state read only selects it. A `-Rk` reissue stays in
//! the series of the number it burns (the current version's `ISSUED` `do_number`), locked by id,
//! so an FY roll or a Settings change never moves a DO to another series; `DoStore::number_state`
//! reads in that same series. DO numbers live in `do_number (n, rev)`;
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
//! link conflict is 2019 `INVOICE_STATE` (409, CR-095) with detail `INVOICE_STATE: …` and rule
//! `do_invoice_conflict`, set in one function. Details are fixed text, never a sqlx message, SQL,
//! constraint detail or bound value.

mod approve;
mod error;
mod facts;
mod ledger_tx;
mod link;
mod series;
mod service;
mod store;

pub use approve::PgApproveStore;
pub use error::{DO_INVOICE_CONFLICT, DO_PACKED, DO_REISSUED, INVOICE_AMBIGUOUS};
pub use facts::{LOGISTICS_FIRM_SENTINEL, PgDoFactsLookup, TRADE_ISSUER_SENTINEL};
pub use link::{
    DO_NUMBER_INSERT_SQL, DOC_INSERT_SQL, DOC_VERSION_INSERT_SQL, INVOICE_LOCK_SQL,
    INVOICE_STAMP_SQL, OUTBOX_NOTIFY_LKS, PACK_LOCK_SEQUENCE, RESOLVE_SQL, TRADE_LOCK_SQL,
};
pub use series::{SERIES_INSERT_SQL, SERIES_LOCK_BY_ID_SQL, SERIES_LOCK_SQL};
pub use service::PgDoService;
pub use store::{PgDoStore, PgPack};

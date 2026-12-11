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
//! CR-068 M20 Postgres `AskStore` (issue #613), so `OpenAnswer<PgAskStore>` can back
//! `PgDoService::new`.
//!
//! [`PgAskStore`] implements `open_answer::AskStore` over `contracts/sql/0005_ask.sql` `ask` (kinds
//! widened by 0210) and the `series` table of 0004. The issuer of the question-number series is a
//! constructor argument, as in `toolaah-delivery`'s `SqlCarrySettleAskHook`; wiring passes the
//! Settings `default_issuer`.
//!
//! **SQL.** Every statement is a `&'static str` with `$n` placeholders and bound values. `payload`
//! and `answer` are bound as JSON text and cast with `::jsonb`. No SQL text is built at run time.
//!
//! **Series.** `next_q_seq` uses the row `(issuer, 'ASK', fy)` that `toolaah-delivery`'s
//! carry-settle hook and 0213 write, with the FY computed in SQL from `now()` in `Asia/Kolkata` as
//! `YY-YY` (FY starts 1 April). The statements repeat the delivery `ASK_SERIES_*_SQL` text exactly,
//! so the two writers lock the same row and never hand out the same number.
//!
//! **Transactions and locks** (`contracts/sql/lock_order.txt`: `series` before `ask`). Each method
//! runs one READ COMMITTED txn that first sets `lock_timeout` to 1 s; it commits only on success
//! and an error drops it, so nothing is written. No method holds both `series` and `ask`.
//! - `next_q_seq`: upsert the series row (`ON CONFLICT DO NOTHING`), lock it `FOR UPDATE` and read
//!   `next_no`, bump `next_no` and `version`, commit and return the value read. A `next_no` that is
//!   `<= 0` is `INTERNAL` and the txn is not committed. The bump commits before `insert_open`, so a
//!   failed insert leaves a gap; a number is never reused.
//! - `insert_open`: one `INSERT … RETURNING id` with `state = 'OPEN'`. A kind with no `kind_str` is
//!   `VALIDATION` before any SQL runs.
//! - `answer_open`: one conditional `UPDATE … WHERE id = $1 AND state = 'OPEN'`; on zero rows a
//!   plain unlocked read tells `NotFound` from `NotOpen`, and nothing is written.
//!
//! **Errors** (04-lld/00-error-codes.md; same map as `toolaah-do`'s `pg/error.rs`): pool timeout
//! and `55P03` are `BUSY`, `40001`/`40P01` are `RETRY_EXHAUSTED` (no retry here), `23505` on
//! `ask.q_no` is `SERIES_CONFLICT`, `22P02` (invalid JSON) and `23514` on the `kind` check are
//! `VALIDATION`, `23503` on `series.issuer_id` is `VALIDATION`, and anything else is `INTERNAL`.
//! Details are fixed text, never a sqlx message, SQL or bound value.
//!
//! Open gaps (two q_no series, FY restart, doc drift, `Ingest`, DO-to-invoice link) are rows in
//! `evidence/CR-068/defects.md`.

mod error;
mod store;

pub use store::PgAskStore;

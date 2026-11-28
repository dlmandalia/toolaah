//! U1.44 M20 asks: `Asks::open` and `Asks::answer` (03-hld-modules §2 M20; 02-prd FR-5).
//!
//! `OpenAnswer` implements the whole `Asks` port over an `AskStore`, inside the M20 row of
//! 04-lld/01-budgets-core (own txn; 15/60/150 ms; 2 MB; `NOT_FOUND`/`VALIDATION`; 1 insert).
//!
//! **Zero writes before the answer.** `open` writes exactly one `OPEN` ask row and nothing else, so
//! no business row changes while the group has not answered. `answer` writes only the ask row
//! (`state`, `answer`, `answered_by`); any member may answer (FR-5 ruling) and `answered_by` is the
//! sender audit. Applying the answer (issuing the DO, adding the alias, ...) belongs to the module
//! that opened the ask, which finds it again through `claim_key`. Every `Err` writes nothing.
//!
//! **Q-nnn.** The number comes from the store's series (`AskStore::next_q_seq`, starting at 1) and
//! is `Q-` plus at least 3 zero-padded digits: `Q-001`, `Q-012`, `Q-1000`. A failed insert may leave
//! a gap; a number is never reused.
//!
//! **Store contract.** `AskStore::insert_open` inserts one row in its own txn.
//! `AskStore::answer_open` is one atomic conditional update (`OPEN -> ANSWERED`), so when two
//! members answer at once exactly one wins and the other gets `NotOpen`. This unit ships no store;
//! W2 wiring supplies the SQL implementation over `contracts/sql/0005_ask.sql`.
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
#![deny(clippy::indexing_slicing, clippy::arithmetic_side_effects)]
// `toolaah_ports::Error` is >= 256 bytes by design (04-lld/00-error-codes §1), so result_large_err
// fires on every fn returning it; allowed here as in contracts/ports/src/service.rs.
#![allow(clippy::result_large_err)]

mod asks;
mod store;

pub use asks::{OpenAnswer, format_q_no, kind_str};
pub use store::{AnswerOutcome, AskStore, NewAsk};

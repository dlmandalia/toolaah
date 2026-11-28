#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! U1.8: party WA numbers 1..n (FR-74) and the exact-match `AliasMatcher`
//! (03-hld-modules §2 M05; 04-lld/01-budgets-core.md M05).

mod matcher;
mod numbers;

pub use matcher::{ExactAliasMatcher, normalize_alias};
pub use numbers::{NumberStore, add_number, normalize_number};

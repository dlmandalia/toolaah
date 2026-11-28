//! PROVISIONAL word table for the MCX-vs-net check (03-hld-channels §1, Dipen open).
//!
//! Every word the `number_kind` logic matches lives here; matching is whole-token and
//! ASCII case-insensitive.

/// First reading of an ambiguous price: the MCX rate (FR-108).
pub const MCX: &str = "mcx";
/// Second reading of an ambiguous price: the final net rate (FR-108).
pub const NET: &str = "net";

/// Words that label a number as a price, so it is not ambiguous (03-hld-channels §1 "bare number").
pub const PRICE_WORDS: &[&str] = &["mcx", "price", "rate", "premium"];
/// The word that follows a peti count (`1 peti`).
pub const PETI: &str = "peti";
/// Words that mark a limit order (GC-01f).
pub const LIMIT_WORDS: &[&str] = &["limit"];
/// Words that mark a top-up (`Total N`, `N more`, `another N`).
pub const TOP_UP_WORDS: &[&str] = &["total", "more", "another"];

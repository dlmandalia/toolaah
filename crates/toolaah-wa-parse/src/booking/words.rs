//! Command words for the booking parser (03-hld-channels §1).
//!
//! PROVISIONAL: the WA command words are still PROPOSED and open with Dipen (`cancel` above all).
//! Change a word here only; the parser holds no command-word literal. Words are lower case and a
//! phrase is its words in order; matching lower-cases the message first.

/// The peti unit after a count: `<n> peti`.
pub(super) const PETI: &str = "peti";

/// Words that make a booking a buy; without one the side is Sell (ADR-010).
pub(super) const BUY: &[&[&str]] = &[&["buy"], &["purchase"], &["order", "confirmed"]];

/// Buy word whose following text is the party: `from <party>`.
pub(super) const FROM: &[&str] = &["from"];

/// MCX price clause, optional `is`: `mcx price [is] <n>`.
pub(super) const MCX_PRICE: &[&str] = &["mcx", "price"];

/// Bare MCX price clause in a booking, optional `is`: `price [is] <n>` (CR-178).
pub(super) const PRICE: &[&str] = &["price"];

/// Optional word after [`MCX_PRICE`] or [`PRICE`].
pub(super) const IS: &[&str] = &["is"];

/// Outright clause: `with gst price <p>`.
pub(super) const WITH_GST_PRICE: &[&str] = &["with", "gst", "price"];

/// Cancel command, first word only: `cancel <party> <n> peti` (PROPOSED).
pub(super) const CANCEL: &str = "cancel";

/// Delivery-hint words, each followed by [`DELIVERY`].
pub(super) const HINT_DAYS: &[&str] = &[
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "today",
];

/// Word that closes a delivery hint: `<day> delivery`.
pub(super) const DELIVERY: &str = "delivery";

/// Delivery-hint phrases taken only as a booking's last unused words (CR-178).
pub(super) const TRAILING_HINTS: &[&[&str]] = &[&["next", "week"]];

/// Limit-order phrases; a message with one is out of scope (FR-61).
pub(super) const LIMIT_ORDER: &[&[&str]] = &[&["limit", "order"], &["stop", "buy", "limit"]];

/// Joining words dropped from the edges of a party.
pub(super) const JOINERS: &[&str] = &["and"];

/// Separator between part-fix lines: `3 peti - 177008 , 1 peti - 176500`.
pub(super) const FIX_LINE_SEP: char = ',';

/// Separator between peti and price inside a part-fix line.
pub(super) const FIX_PRICE_SEP: &str = "-";

/// `Intent.kind` for a booking (FR-61).
pub(super) const KIND_TRADE: &str = "trade";

/// `Intent.kind` for an MCX fix (FR-61).
pub(super) const KIND_FIX: &str = "fix";

/// `Intent.kind` for a cancel (FR-61).
pub(super) const KIND_CANCEL: &str = "cancel";

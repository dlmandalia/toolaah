//! U2.34: the words the qty-cut reader uses, in one place (03-hld-delta-v027 §2 SC-16).
//!
//! Words are lower case; a phrase's words are split on spaces and `-`, and matching lower-cases
//! the message first.

/// What a cut word means: a cut alone, or a square-off that also marks the MCX rate after it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Cut {
    Cut,
    SquareOff,
}

/// Every cut and square-off wording (B3: no fixed command word). Moves to Settings later
/// (03-hld-delta-v027 §5, open). A bare `cancel` is the cancel command (FR-48), not a cut.
pub(super) const CUT_WORDS: &[(&str, Cut)] = &[
    ("cut", Cut::Cut),
    ("reduce", Cut::Cut),
    ("less", Cut::Cut),
    ("part cancel", Cut::Cut),
    ("cancel part", Cut::Cut),
    ("partial cancel", Cut::Cut),
    ("square off", Cut::SquareOff),
    ("squared off", Cut::SquareOff),
    ("sq off", Cut::SquareOff),
    ("sq-off", Cut::SquareOff),
    ("sqoff", Cut::SquareOff),
];

/// Words after which a number is the MCX rate (square-off words count too).
pub(super) const RATE_MARKERS: &[&str] = &["mcx", "rate", "@", "at"];

/// Currency prefixes allowed before the rate.
pub(super) const CURRENCY: &[&str] = &["₹", "rs"];

/// Unit words after the qty and the unit code each gives (contracts/sql/0001_unit_commodity.sql).
pub(super) const UNITS: &[(&str, &str)] = &[
    ("kg", "kg"),
    ("kgs", "kg"),
    ("kilo", "kg"),
    ("kilos", "kg"),
    ("g", "g"),
    ("gm", "g"),
    ("gms", "g"),
    ("gram", "g"),
    ("grams", "g"),
];

/// `Intent.kind` for a qty cut (FR-126).
pub(super) const KIND: &str = "qty_cut";

/// `unsure_fields` names (schemas/wa_intent.schema.json).
pub(super) const QTY_FIELD: &str = "qty";
pub(super) const MCX_FIELD: &str = "mcx";

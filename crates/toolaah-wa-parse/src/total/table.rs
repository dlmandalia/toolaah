//! U1.53: the words and strings the "Total N" reader uses, in one place (03-hld-channels §1).

/// Command words that start "Total N" (03-hld-channels §1 top-up row). PROVISIONAL: the WA
/// words are PROPOSED until Dipen confirms them.
pub const COMMAND_WORDS: &[&str] = &["total"];

/// Optional unit words after N (03-hld-channels §1). PROVISIONAL: the WA words are PROPOSED
/// until Dipen confirms them.
pub const UNIT_WORDS: &[&str] = &["peti"];

/// `Intent.kind` for "Total N" (03-hld-channels §1 `top-up` row). PROVISIONAL: the schema
/// leaves `kind` a free string.
pub const KIND: &str = "top_up";

/// `Intent.total_mode` for "Total N" (FR-70). PROVISIONAL: the schema leaves `total_mode` a
/// free string.
pub const TOTAL_MODE: &str = "total";

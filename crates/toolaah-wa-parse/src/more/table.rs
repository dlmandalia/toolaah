//! U1.54 command words and intent strings for "N more" / "another N" (03-hld-channels §1).
//! The only place these spellings live; `parse_more` builds its pattern from them.

/// Word after N, as in "10 more". PROVISIONAL: WA words are PROPOSED (03-hld-channels §1).
pub const SUFFIX_WORDS: &[&str] = &["more"];

/// Word before N, as in "another 10". PROVISIONAL: WA words are PROPOSED (03-hld-channels §1).
pub const PREFIX_WORDS: &[&str] = &["another"];

/// Optional unit word straight after N. PROVISIONAL: WA words are PROPOSED (03-hld-channels §1).
pub const UNIT_WORDS: &[&str] = &["peti"];

/// `Intent.kind` for a match. PROVISIONAL: `top-up` row name (03-hld-channels §1).
pub const KIND: &str = "top_up";

/// `Intent.total_mode` for a match. PROVISIONAL: free string in wa_intent (03-hld-channels §1).
pub const TOTAL_MODE: &str = "more";

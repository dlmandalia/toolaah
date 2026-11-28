//! U1.54: "N more" / "another N" read as a new trade of N peti (FR-71; 03-hld-channels §1).
//! The wave integrator calls `parse_more` from the single `impl WaParse`.

pub mod table;

use std::sync::LazyLock;

use regex::Regex;
use toolaah_ports::{Intent, ParseCtx, ParseErr};

use table::{KIND, PREFIX_WORDS, SUFFIX_WORDS, TOTAL_MODE, UNIT_WORDS};

/// Whole-text pattern: group `n` is N in the suffix form, group `m` in the prefix form.
/// `None` if it fails to build; `parse_more` then answers `Unknown`.
static PATTERN: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let unit = alternation(UNIT_WORDS);
    let suffix = alternation(SUFFIX_WORDS);
    let prefix = alternation(PREFIX_WORDS);
    let pattern = format!(
        r"(?i)\A(?:(?P<n>[0-9]+)(?:\s+{unit})?\s+{suffix}|{prefix}\s+(?P<m>[0-9]+)(?:\s+{unit})?)\z"
    );
    Regex::new(&pattern).ok()
});

/// `(?:a|b)` over the escaped words.
fn alternation(words: &[&str]) -> String {
    let escaped: Vec<String> = words.iter().map(|w| regex::escape(w)).collect();
    format!("(?:{})", escaped.join("|"))
}

/// Reads "N more" or "another N" (optional unit word after N) into a top-up intent.
/// Anything else, including N above `u32::MAX`, is `ParseErr::Unknown`.
pub fn parse_more(text: &str, ctx: &ParseCtx) -> Result<Intent, ParseErr> {
    let pattern = PATTERN.as_ref().ok_or(ParseErr::Unknown)?;
    let caps = pattern.captures(text.trim()).ok_or(ParseErr::Unknown)?;
    let digits = caps
        .name("n")
        .or_else(|| caps.name("m"))
        .ok_or(ParseErr::Unknown)?;
    let peti = digits
        .as_str()
        .parse::<u32>()
        .map_err(|_| ParseErr::Unknown)?;
    let mut intent = Intent::default();
    intent.peti = Some(peti);
    intent.kind = Some(KIND.to_owned());
    intent.total_mode = Some(TOTAL_MODE.to_owned());
    intent.reply_to_msg_id = ctx.reply_to_msg_id.clone();
    Ok(intent)
}

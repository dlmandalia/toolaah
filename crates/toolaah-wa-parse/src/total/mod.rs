//! U1.53 (M23): "Total N" reader (FR-70; 03-hld-channels §1 top-up row).

pub mod table;

use std::sync::LazyLock;

use regex::Regex;
use toolaah_ports::{Intent, ParseCtx, ParseErr};

use table::{COMMAND_WORDS, KIND, TOTAL_MODE, UNIT_WORDS};

/// `<command> <N> [<unit>]`, case-insensitive, built once from the table. `None` if the
/// pattern fails to build, which `parse_total` reads as `Unknown`.
static PATTERN: LazyLock<Option<Regex>> = LazyLock::new(|| {
    let pattern = format!(
        r"(?i)^(?:{})\s+(?P<n>[0-9]+)(?:\s+(?:{}))?$",
        alternation(COMMAND_WORDS),
        alternation(UNIT_WORDS)
    );
    Regex::new(&pattern).ok()
});

fn alternation(words: &[&str]) -> String {
    words
        .iter()
        .map(|word| regex::escape(word))
        .collect::<Vec<_>>()
        .join("|")
}

/// Reads "Total N" (optionally "Total N peti") into a top-up intent with `peti = N`
/// (FR-70). N is ASCII digits that fit in `u32`; anything else, including trailing text,
/// is `Unknown`. Only `ctx.reply_to_msg_id` is read.
pub fn parse_total(text: &str, ctx: &ParseCtx) -> Result<Intent, ParseErr> {
    let peti = PATTERN
        .as_ref()
        .and_then(|re| re.captures(text.trim()))
        .and_then(|caps| caps.name("n"))
        .and_then(|n| n.as_str().parse::<u32>().ok())
        .ok_or(ParseErr::Unknown)?;
    let mut intent = Intent::default();
    intent.kind = Some(KIND.to_owned());
    intent.peti = Some(peti);
    intent.total_mode = Some(TOTAL_MODE.to_owned());
    intent.reply_to_msg_id = ctx.reply_to_msg_id.clone();
    Ok(intent)
}

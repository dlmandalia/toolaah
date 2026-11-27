// Reads the source text of the job B bundle out of docs/ai-prompts.md at run
// time, so a change to the doc fails the match tests.

use std::path::Path;

use crate::bundle::{PromptError, read_text};

pub struct Source {
    /// §3 shared system prompt header.
    pub header: String,
    /// §5 job B system text.
    pub job_text: String,
    /// §5 schema block, unparsed.
    pub schema: String,
    /// §5 heading line.
    pub heading: String,
}

const DOC: &str = "docs/ai-prompts.md";

fn missing(what: &str) -> PromptError {
    PromptError::Missing {
        file: format!("{DOC} {what}"),
    }
}

/// Body of the first fenced block after the first line that starts with
/// `marker`, at or after line `from`. Returns the body and the line after it.
fn fenced_after(lines: &[&str], from: usize, marker: &str) -> Result<(String, usize), PromptError> {
    let start = lines
        .iter()
        .skip(from)
        .position(|l| l.starts_with(marker))
        .map(|i| i + from)
        .ok_or_else(|| missing(marker))?;
    let open = lines
        .iter()
        .skip(start + 1)
        .position(|l| l.starts_with("```"))
        .map(|i| i + start + 1)
        .ok_or_else(|| missing(marker))?;
    let close = lines
        .iter()
        .skip(open + 1)
        .position(|l| l.starts_with("```"))
        .map(|i| i + open + 1)
        .ok_or_else(|| missing(marker))?;
    Ok((lines[open + 1..close].join("\n"), close + 1))
}

pub fn load() -> Result<Source, PromptError> {
    let text = read_text(&Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(DOC))?;
    let lines: Vec<&str> = text.lines().collect();
    let (header, _) = fenced_after(&lines, 0, "## 3. ")?;
    let sec5 = lines
        .iter()
        .position(|l| l.starts_with("## 5. "))
        .ok_or_else(|| missing("## 5. "))?;
    let (job_text, next) = fenced_after(&lines, sec5, "**System:** header +")?;
    let (schema, _) = fenced_after(&lines, next, "**Schema** (`doc_extract.schema.json`):")?;
    Ok(Source {
        header,
        job_text,
        schema,
        heading: lines[sec5].to_owned(),
    })
}

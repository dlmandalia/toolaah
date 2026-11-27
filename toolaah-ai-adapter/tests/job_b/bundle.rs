// Read-only loader for a prompt bundle `prompts/<job>/v<N>/` (docs/ai-prompts.md
// §7.6): system.txt, user.tmpl, schema.json, examples.jsonl. Never writes.

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::schema::{check_strict, validate};

pub const JOB: &str = "doc_extract";

#[derive(Debug, PartialEq)]
pub enum PromptError {
    Missing { file: String },
    Unreadable { file: String, reason: String },
    Empty { file: String },
    BadJson { file: String, line: usize },
    NotStrict { path: String },
    Golden { id: String, reason: String },
}

#[derive(Debug)]
pub struct Golden {
    pub id: String,
    pub input: Value,
    pub expected: Value,
}

#[derive(Debug)]
pub struct Bundle {
    pub system: String,
    pub template: String,
    pub schema: Value,
    pub goldens: Vec<Golden>,
}

pub fn v1_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../prompts/job_b/v1")
}

/// Reads a text file and normalises CRLF to LF.
pub fn read_text(path: &Path) -> Result<String, PromptError> {
    let file = path.display().to_string();
    match fs::read_to_string(path) {
        Ok(text) => Ok(text.replace("\r\n", "\n")),
        Err(e) if e.kind() == ErrorKind::NotFound => Err(PromptError::Missing { file }),
        Err(e) => Err(PromptError::Unreadable {
            file,
            reason: e.to_string(),
        }),
    }
}

fn read_nonempty(dir: &Path, name: &str) -> Result<String, PromptError> {
    let text = read_text(&dir.join(name))?;
    if text.trim().is_empty() {
        return Err(PromptError::Empty {
            file: name.to_owned(),
        });
    }
    Ok(text)
}

/// Shape of a golden `input`: the serialized object user.tmpl puts in `<input>`.
fn input_schema() -> Value {
    json!({"type":"object","additionalProperties":false,"required":["file","pages","text"],
        "properties":{"file":{"type":"string"},"pages":{"type":"integer"},"text":{"type":["string","null"]}}})
}

fn golden(schema: &Value, line_no: usize, value: Value) -> Result<Golden, PromptError> {
    let mut obj = match value {
        Value::Object(obj) => obj,
        _ => {
            return Err(PromptError::Golden {
                id: format!("line {line_no}"),
                reason: "not a JSON object".to_owned(),
            });
        }
    };
    let id = match obj.remove("id") {
        Some(Value::String(id)) if !id.is_empty() => id,
        _ => {
            return Err(PromptError::Golden {
                id: format!("line {line_no}"),
                reason: "no string id".to_owned(),
            });
        }
    };
    let fail = |reason: String| PromptError::Golden {
        id: id.clone(),
        reason,
    };
    let input = obj
        .remove("input")
        .ok_or_else(|| fail("no input".to_owned()))?;
    let expected = obj
        .remove("expected")
        .ok_or_else(|| fail("no expected".to_owned()))?;
    if let Some(key) = obj.keys().next() {
        return Err(fail(format!("extra key {key}")));
    }
    validate(&input_schema(), &input, "input").map_err(fail)?;
    validate(schema, &expected, "expected").map_err(fail)?;
    Ok(Golden {
        id,
        input,
        expected,
    })
}

pub fn load(dir: &Path) -> Result<Bundle, PromptError> {
    let system = read_nonempty(dir, "system.txt")?;
    let template = read_nonempty(dir, "user.tmpl")?;
    let schema_text = read_nonempty(dir, "schema.json")?;
    let schema: Value = serde_json::from_str(&schema_text).map_err(|e| PromptError::BadJson {
        file: "schema.json".to_owned(),
        line: e.line(),
    })?;
    check_strict(&schema)?;

    let examples = read_nonempty(dir, "examples.jsonl")?;
    let mut goldens = Vec::new();
    let mut ids = BTreeSet::new();
    for (i, line) in examples.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let value: Value = serde_json::from_str(line).map_err(|_| PromptError::BadJson {
            file: "examples.jsonl".to_owned(),
            line: i + 1,
        })?;
        let g = golden(&schema, i + 1, value)?;
        if !ids.insert(g.id.clone()) {
            return Err(PromptError::Golden {
                id: g.id,
                reason: "duplicate id".to_owned(),
            });
        }
        goldens.push(g);
    }
    Ok(Bundle {
        system,
        template,
        schema,
        goldens,
    })
}

/// Fills `{ctx}` and `{input}` in one pass, so placeholder text inside the
/// filled values is never expanded again.
pub fn fill(template: &str, ctx: &Value, input: &Value) -> Result<String, PromptError> {
    let bad = |_| PromptError::BadJson {
        file: "user.tmpl".to_owned(),
        line: 0,
    };
    let ctx = serde_json::to_string(ctx).map_err(bad)?;
    let input = serde_json::to_string(input).map_err(bad)?;
    let mut out = String::new();
    let mut rest = template;
    while let Some(c) = rest.chars().next() {
        if let Some(tail) = rest.strip_prefix("{ctx}") {
            out.push_str(&ctx);
            rest = tail;
        } else if let Some(tail) = rest.strip_prefix("{input}") {
            out.push_str(&input);
            rest = tail;
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    Ok(out)
}

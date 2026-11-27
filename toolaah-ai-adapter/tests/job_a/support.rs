//! Test-only loader, template filler and strict-schema checker for the job A
//! prompt files (U1.80). Nothing here panics: every helper returns
//! `Result<_, PromptError>`, and only the test functions assert.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

/// Keywords the strict schema may use, and the only ones the checker knows.
pub const KEYWORDS: &[&str] = &[
    "type",
    "enum",
    "required",
    "additionalProperties",
    "properties",
    "items",
];

/// A typed failure from loading or checking a prompt version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptError {
    /// The file does not exist.
    Missing { path: PathBuf },
    /// The file exists but could not be read.
    Io { path: PathBuf, kind: ErrorKind },
    /// Invalid JSON: `line` is the 1-based jsonl line, or 0 for a whole-file JSON.
    BadJson { path: PathBuf, line: usize },
    /// A case breaks its schema. `case` is the golden id, or `line N`.
    SchemaViolation {
        path: PathBuf,
        case: String,
        pointer: String,
    },
    /// The schema itself breaks a strict rule (docs/ai-prompts.md §1).
    StrictRule { path: PathBuf, pointer: String },
    /// A template placeholder is unknown, missing or repeated.
    Placeholder { name: String },
    /// A fenced block is missing from a section of docs/ai-prompts.md.
    DocBlock { section: String },
}

/// One few-shot example line.
#[derive(Debug, Clone)]
pub struct Example {
    pub input: Value,
    pub output: Value,
}

/// One golden case line.
#[derive(Debug, Clone)]
pub struct GoldenCase {
    pub id: String,
    pub ctx: Value,
    pub input: Value,
    pub expected: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    Lit(String),
    Ctx,
    Input,
}

/// A parsed `user.tmpl` with exactly one `{ctx}` and one `{input}`.
#[derive(Debug, Clone)]
pub struct Template {
    parts: Vec<Part>,
}

/// Every file of one prompt version, loaded and checked.
#[derive(Debug, Clone)]
pub struct PromptSet {
    pub system: String,
    pub template: Template,
    pub schema: Value,
    pub examples: Vec<Example>,
    pub golden: Vec<GoldenCase>,
}

/// The job A input object (docs/ai-prompts.md §4 user template).
pub fn input_schema() -> Value {
    json!({"type":"object","additionalProperties":false,
        "required":["text","sender","time","reply_to","edited"],
        "properties":{"text":{"type":"string"},"sender":{"type":"string"},"time":{"type":"string"},
            "reply_to":{"type":["object","null"],"additionalProperties":false,"required":["msg_id","text"],
                "properties":{"msg_id":{"type":"string"},"text":{"type":"string"}}},
            "edited":{"type":"boolean"}}})
}

/// Reads a text file and normalises CRLF to LF (Windows checkouts).
pub fn read_text(path: &Path) -> Result<String, PromptError> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text.replace("\r\n", "\n")),
        Err(e) if e.kind() == ErrorKind::NotFound => Err(PromptError::Missing {
            path: path.to_path_buf(),
        }),
        Err(e) => Err(PromptError::Io {
            path: path.to_path_buf(),
            kind: e.kind(),
        }),
    }
}

/// Reads a whole-file JSON value.
pub fn read_json(path: &Path) -> Result<Value, PromptError> {
    let text = read_text(path)?;
    serde_json::from_str(&text).map_err(|_| PromptError::BadJson {
        path: path.to_path_buf(),
        line: 0,
    })
}

/// Reads a jsonl file: one JSON value per line, no blank lines.
pub fn read_jsonl(path: &Path) -> Result<Vec<Value>, PromptError> {
    let text = read_text(path)?;
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let value = serde_json::from_str(line).map_err(|_| PromptError::BadJson {
            path: path.to_path_buf(),
            line: i + 1,
        })?;
        out.push(value);
    }
    Ok(out)
}

/// Reads `schema.json` and checks it against the strict rules.
pub fn load_schema(path: &Path) -> Result<Value, PromptError> {
    let schema = read_json(path)?;
    check_strict_rules(&schema, path)?;
    Ok(schema)
}

/// Reads `examples.jsonl`; every line must be `{input, output}` with a valid output.
pub fn load_examples(path: &Path, schema: &Value) -> Result<Vec<Example>, PromptError> {
    let line_schema = json!({"type":"object","additionalProperties":false,"required":["input","output"],
        "properties":{"input":input_schema(),"output":schema}});
    let mut out = Vec::new();
    for (i, line) in read_jsonl(path)?.into_iter().enumerate() {
        check(&line_schema, &line, path, &format!("line {}", i + 1))?;
        out.push(Example {
            input: field(&line, "input"),
            output: field(&line, "output"),
        });
    }
    Ok(out)
}

/// Reads `golden.jsonl`; every line must be `{id, ctx, input, expected}` with a valid expected.
pub fn load_golden(path: &Path, schema: &Value) -> Result<Vec<GoldenCase>, PromptError> {
    let line_schema = json!({"type":"object","additionalProperties":false,
        "required":["id","ctx","input","expected"],
        "properties":{"id":{"type":"string"},"ctx":{"type":"object"},"input":input_schema(),"expected":schema}});
    let mut out = Vec::new();
    for (i, line) in read_jsonl(path)?.into_iter().enumerate() {
        let case = match line.get("id").and_then(Value::as_str) {
            Some(id) => id.to_string(),
            None => format!("line {}", i + 1),
        };
        check(&line_schema, &line, path, &case)?;
        out.push(GoldenCase {
            id: case,
            ctx: field(&line, "ctx"),
            input: field(&line, "input"),
            expected: field(&line, "expected"),
        });
    }
    Ok(out)
}

/// Reads and parses `user.tmpl`.
pub fn load_template(path: &Path) -> Result<Template, PromptError> {
    parse_template(&read_text(path)?)
}

/// Loads every file of a prompt version folder.
pub fn load_prompt_set(dir: &Path) -> Result<PromptSet, PromptError> {
    let system = read_text(&dir.join("system.txt"))?;
    let template = load_template(&dir.join("user.tmpl"))?;
    let schema = load_schema(&dir.join("schema.json"))?;
    let examples = load_examples(&dir.join("examples.jsonl"), &schema)?;
    let golden = load_golden(&dir.join("golden.jsonl"), &schema)?;
    Ok(PromptSet {
        system,
        template,
        schema,
        examples,
        golden,
    })
}

/// Splits a template into literals and `{name}` placeholders. Only `{ctx}`
/// and `{input}` are known, and each must appear exactly once.
pub fn parse_template(text: &str) -> Result<Template, PromptError> {
    let mut parts = Vec::new();
    let mut lit = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '{' {
            lit.push(c);
            continue;
        }
        let mut name = String::new();
        let mut closed = false;
        while let Some(&n) = chars.peek() {
            if n == '}' {
                chars.next();
                closed = true;
                break;
            }
            if !(n.is_ascii_alphanumeric() || n == '_') {
                break;
            }
            name.push(n);
            chars.next();
        }
        if !closed || name.is_empty() {
            lit.push('{');
            lit.push_str(&name);
            if closed {
                lit.push('}');
            }
            continue;
        }
        let part = match name.as_str() {
            "ctx" => Part::Ctx,
            "input" => Part::Input,
            _ => return Err(PromptError::Placeholder { name }),
        };
        if !lit.is_empty() {
            parts.push(Part::Lit(std::mem::take(&mut lit)));
        }
        parts.push(part);
    }
    if !lit.is_empty() {
        parts.push(Part::Lit(lit));
    }
    for (slot, name) in [(Part::Ctx, "ctx"), (Part::Input, "input")] {
        if parts.iter().filter(|p| **p == slot).count() != 1 {
            return Err(PromptError::Placeholder {
                name: name.to_string(),
            });
        }
    }
    Ok(Template { parts })
}

impl Template {
    /// Fills `{ctx}` and `{input}` with compact JSON, in one pass.
    pub fn fill(&self, ctx: &Value, input: &Value) -> Result<String, PromptError> {
        let mut out = String::new();
        for part in &self.parts {
            match part {
                Part::Lit(s) => out.push_str(s),
                Part::Ctx => out.push_str(&ctx.to_string()),
                Part::Input => out.push_str(&input.to_string()),
            }
        }
        Ok(out)
    }
}

/// Checks one value against a strict schema; `case` names it in the error.
pub fn check(schema: &Value, value: &Value, path: &Path, case: &str) -> Result<(), PromptError> {
    validate(schema, value, "").map_err(|pointer| PromptError::SchemaViolation {
        path: path.to_path_buf(),
        case: case.to_string(),
        pointer,
    })
}

/// Checks `value` against a strict schema. `Err` carries the JSON pointer of
/// the first failing value (or missing key) under `ptr`.
fn validate(schema: &Value, value: &Value, ptr: &str) -> Result<(), String> {
    let Some(node) = schema.as_object() else {
        return Err(ptr.to_string());
    };
    if node.keys().any(|k| !KEYWORDS.contains(&k.as_str())) {
        return Err(ptr.to_string());
    }
    if let Some(ty) = node.get("type") {
        let ok = match ty {
            Value::String(t) => type_matches(t, value),
            Value::Array(ts) => ts
                .iter()
                .filter_map(Value::as_str)
                .any(|t| type_matches(t, value)),
            _ => false,
        };
        if !ok {
            return Err(ptr.to_string());
        }
    }
    if let Some(allowed) = node.get("enum")
        && !allowed.as_array().is_some_and(|a| a.contains(value))
    {
        return Err(ptr.to_string());
    }
    if let Some(obj) = value.as_object() {
        let props = node.get("properties").and_then(Value::as_object);
        if let Some(required) = node.get("required").and_then(Value::as_array) {
            for key in required.iter().filter_map(Value::as_str) {
                if !obj.contains_key(key) {
                    return Err(child(ptr, key));
                }
            }
        }
        if node.get("additionalProperties") == Some(&Value::Bool(false)) {
            for key in obj.keys() {
                if !props.is_some_and(|p| p.contains_key(key)) {
                    return Err(child(ptr, key));
                }
            }
        }
        if let Some(props) = props {
            for (key, sub) in props {
                if let Some(v) = obj.get(key) {
                    validate(sub, v, &child(ptr, key))?;
                }
            }
        }
    }
    if let (Some(items), Some(arr)) = (node.get("items"), value.as_array()) {
        for (i, v) in arr.iter().enumerate() {
            validate(items, v, &child(ptr, &i.to_string()))?;
        }
    }
    Ok(())
}

/// The strict rules of docs/ai-prompts.md §1, at every level: root `type`
/// `object`; every node has a `type` and only known keywords; every object
/// has `properties`, lists each of them in `required` (and nothing else) and
/// sets `additionalProperties:false`; a nullable enum lists `null`.
/// `StrictRule` carries the schema pointer of the first broken node.
pub fn check_strict_rules(schema: &Value, path: &Path) -> Result<(), PromptError> {
    let root_ok = schema.get("type") == Some(&Value::String("object".to_string()));
    let result = if root_ok {
        strict_node(schema, "")
    } else {
        Err("/type".to_string())
    };
    result.map_err(|pointer| PromptError::StrictRule {
        path: path.to_path_buf(),
        pointer,
    })
}

fn strict_node(schema: &Value, ptr: &str) -> Result<(), String> {
    let node = schema.as_object().ok_or_else(|| ptr.to_string())?;
    if node.keys().any(|k| !KEYWORDS.contains(&k.as_str())) {
        return Err(ptr.to_string());
    }
    let types: Vec<&str> = match node.get("type") {
        Some(Value::String(t)) => vec![t.as_str()],
        Some(Value::Array(ts)) if ts.iter().all(Value::is_string) => {
            ts.iter().filter_map(Value::as_str).collect()
        }
        _ => return Err(child(ptr, "type")),
    };
    if let Some(allowed) = node.get("enum") {
        let list = allowed.as_array().ok_or_else(|| child(ptr, "enum"))?;
        if types.contains(&"null") != list.contains(&Value::Null) {
            return Err(child(ptr, "enum"));
        }
    }
    let is_object = types.contains(&"object");
    let props = node.get("properties");
    if is_object || props.is_some() {
        let props: &Map<String, Value> = props
            .and_then(Value::as_object)
            .filter(|_| is_object)
            .ok_or_else(|| child(ptr, "properties"))?;
        if node.get("additionalProperties") != Some(&Value::Bool(false)) {
            return Err(child(ptr, "additionalProperties"));
        }
        let required: Vec<&str> = node
            .get("required")
            .and_then(Value::as_array)
            .map(|r| r.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if required.len() != props.len() || props.keys().any(|k| !required.contains(&k.as_str())) {
            return Err(child(ptr, "required"));
        }
        for (key, sub) in props {
            strict_node(sub, &child(&child(ptr, "properties"), key))?;
        }
    } else if node.contains_key("required") || node.contains_key("additionalProperties") {
        return Err(ptr.to_string());
    }
    if let Some(items) = node.get("items") {
        if !types.contains(&"array") {
            return Err(child(ptr, "items"));
        }
        strict_node(items, &child(ptr, "items"))?;
    } else if types.contains(&"array") {
        return Err(child(ptr, "items"));
    }
    Ok(())
}

fn type_matches(t: &str, value: &Value) -> bool {
    match t {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value.is_i64() || value.is_u64(),
        "boolean" => value.is_boolean(),
        "null" => value.is_null(),
        _ => false,
    }
}

/// RFC 6901 child pointer.
fn child(ptr: &str, key: &str) -> String {
    format!("{ptr}/{}", key.replace('~', "~0").replace('/', "~1"))
}

fn field(value: &Value, key: &str) -> Value {
    value.get(key).cloned().unwrap_or(Value::Null)
}

/// The fenced code blocks of one `## <n>.` section of a markdown document,
/// each as its lines joined with a trailing `\n`.
pub fn doc_blocks(doc: &str, heading: &str) -> Result<Vec<String>, PromptError> {
    let mut blocks = Vec::new();
    let mut in_section = false;
    let mut current: Option<String> = None;
    for line in doc.lines() {
        if line.starts_with("## ") {
            if in_section {
                break;
            }
            in_section = line.starts_with(heading);
            continue;
        }
        if !in_section {
            continue;
        }
        if line.starts_with("```") {
            match current.take() {
                Some(block) => blocks.push(block),
                None => current = Some(String::new()),
            }
            continue;
        }
        if let Some(block) = current.as_mut() {
            block.push_str(line);
            block.push('\n');
        }
    }
    if blocks.is_empty() {
        return Err(PromptError::DocBlock {
            section: heading.to_string(),
        });
    }
    Ok(blocks)
}

/// Every file under `dir` (recursive) with its bytes, keyed by relative path.
pub fn snapshot(dir: &Path) -> Result<BTreeMap<PathBuf, Vec<u8>>, PromptError> {
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let io = |e: std::io::Error| PromptError::Io {
            path: d.clone(),
            kind: e.kind(),
        };
        for entry in fs::read_dir(&d).map_err(io)? {
            let path = entry.map_err(io)?.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let bytes = fs::read(&path).map_err(|e| PromptError::Io {
                    path: path.clone(),
                    kind: e.kind(),
                })?;
                let rel = path
                    .strip_prefix(dir)
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|_| path.clone());
                out.insert(rel, bytes);
            }
        }
    }
    Ok(out)
}

//! Loads the read-only inputs under `contracts/` and resolves `$ref`s across them.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// The OpenAPI root, as a document key.
pub const CORE: &str = "contracts/openapi/core-v1.yaml";
const PATHS_DIR: &str = "contracts/openapi/paths";
const SCHEMAS_DIR: &str = "contracts/schemas";
const ERRORS: &str = "contracts/errors.toml";

/// HTTP methods an OpenAPI path item may hold, in a fixed order.
const METHODS: &[&str] = &["get", "put", "post", "patch", "delete"];

/// One `[[error]]` entry of `contracts/errors.toml`.
pub struct ErrorEntry {
    pub num: u16,
    pub code: String,
    pub http: Option<u16>,
}

/// A schema and the document it sits in (for resolving its relative `$ref`s).
#[derive(Clone)]
pub struct SchemaAt {
    pub doc: String,
    pub schema: Value,
}

/// One OpenAPI operation with its JSON request and success bodies.
pub struct Operation {
    pub id: String,
    pub request: Option<SchemaAt>,
    pub response: Option<SchemaAt>,
}

/// Every input document, keyed by its `/`-joined path relative to the repo.
pub struct Contract {
    pub root: PathBuf,
    pub docs: BTreeMap<String, Value>,
    pub errors: Vec<ErrorEntry>,
}

/// The `.json`/`.yaml` files directly in `dir` ending in `suffix`, sorted.
fn listed(root: &Path, dir: &str, suffix: &str) -> Result<Vec<String>, String> {
    let read = fs::read_dir(root.join(dir)).map_err(|e| format!("reading {dir}: {e}"))?;
    let mut keys = Vec::new();
    for entry in read {
        let entry = entry.map_err(|e| format!("reading {dir}: {e}"))?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|n| format!("{dir}: {n:?} is not UTF-8"))?;
        if name.ends_with(suffix) && entry.path().is_file() {
            keys.push(format!("{dir}/{name}"));
        }
    }
    keys.sort();
    Ok(keys)
}

/// Reads a repo-relative file as text.
pub fn read(root: &Path, key: &str) -> Result<String, String> {
    fs::read_to_string(root.join(key)).map_err(|e| format!("reading {key}: {e}"))
}

impl Contract {
    pub fn load(root: &Path) -> Result<Self, String> {
        let mut docs = BTreeMap::new();
        let mut yaml = vec![CORE.to_string()];
        yaml.extend(listed(root, PATHS_DIR, ".yaml")?);
        for key in yaml {
            let value: Value = serde_yaml::from_str(&read(root, &key)?)
                .map_err(|e| format!("parsing {key}: {e}"))?;
            docs.insert(key, value);
        }
        for key in listed(root, SCHEMAS_DIR, ".schema.json")? {
            let value: Value = serde_json::from_str(&read(root, &key)?)
                .map_err(|e| format!("parsing {key}: {e}"))?;
            docs.insert(key, value);
        }
        let errors = load_errors(&read(root, ERRORS)?)?;
        Ok(Contract {
            root: root.to_path_buf(),
            docs,
            errors,
        })
    }

    /// The JSON schema documents (`contracts/schemas/*.schema.json`), sorted.
    pub fn json_schemas(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.docs
            .iter()
            .filter(|(key, _)| key.starts_with(SCHEMAS_DIR))
    }

    pub fn core(&self) -> &Value {
        &self.docs[CORE]
    }

    /// Resolves `reference` written in document `base` to (document, value).
    pub fn resolve(&self, base: &str, reference: &str) -> Result<(String, &Value), String> {
        let (file, pointer) = reference.split_once('#').unwrap_or((reference, ""));
        let doc = if file.is_empty() {
            base.to_string()
        } else {
            join(base, file)
        };
        let mut value = self
            .docs
            .get(&doc)
            .ok_or_else(|| format!("{base}: $ref {reference}: no document {doc}"))?;
        for token in pointer.split('/').skip(1) {
            let token = token.replace("~1", "/").replace("~0", "~");
            value = match value {
                Value::Object(map) => map.get(&token),
                Value::Array(items) => token.parse::<usize>().ok().and_then(|i| items.get(i)),
                _ => None,
            }
            .ok_or_else(|| format!("{base}: $ref {reference} does not resolve"))?;
        }
        Ok((doc, value))
    }

    /// Follows `$ref` chains until a value without one.
    pub fn deref<'a>(&'a self, doc: &str, value: &'a Value) -> Result<(String, &'a Value), String> {
        let mut doc = doc.to_string();
        let mut value = value;
        while let Some(reference) = value.get("$ref").and_then(Value::as_str) {
            let (next, target) = self.resolve(&doc, reference)?;
            doc = next;
            value = target;
        }
        Ok((doc, value))
    }

    /// Every operation in `core-v1.yaml` `paths`, sorted by `operationId`.
    pub fn operations(&self) -> Result<Vec<Operation>, String> {
        let paths = self.core()["paths"]
            .as_object()
            .ok_or(format!("{CORE}: no paths map"))?;
        let mut ops: BTreeMap<String, Operation> = BTreeMap::new();
        for (path, item) in paths {
            let (doc, item) = self.deref(CORE, item)?;
            for method in METHODS {
                let Some(op) = item.get(*method) else {
                    continue;
                };
                let id = op["operationId"]
                    .as_str()
                    .ok_or_else(|| format!("{doc}: {method} {path} has no operationId"))?
                    .to_string();
                let request = match op.get("requestBody") {
                    Some(body) => {
                        let (doc, body) = self.deref(&doc, body)?;
                        json_schema(&doc, body)
                    }
                    None => None,
                };
                let response = self.success_body(&doc, op)?;
                let previous = ops.insert(
                    id.clone(),
                    Operation {
                        id: id.clone(),
                        request,
                        response,
                    },
                );
                if previous.is_some() {
                    return Err(format!("operationId {id} is used twice"));
                }
            }
        }
        Ok(ops.into_values().collect())
    }

    /// The lowest 2xx response with an `application/json` body, or the
    /// `x-event-data` schema of a `text/event-stream` body.
    fn success_body(&self, doc: &str, op: &Value) -> Result<Option<SchemaAt>, String> {
        let Some(responses) = op.get("responses").and_then(Value::as_object) else {
            return Ok(None);
        };
        let mut codes: Vec<(u16, &Value)> = responses
            .iter()
            .filter_map(|(code, resp)| code.parse::<u16>().ok().map(|c| (c, resp)))
            .filter(|(code, _)| (200..300).contains(code))
            .collect();
        codes.sort_by_key(|(code, _)| *code);
        for (_, resp) in codes {
            let (doc, resp) = self.deref(doc, resp)?;
            if let Some(found) = json_schema(&doc, resp) {
                return Ok(Some(found));
            }
            if let Some(data) = resp.pointer("/content/text~1event-stream/schema/x-event-data") {
                return Ok(Some(SchemaAt {
                    doc,
                    schema: data.clone(),
                }));
            }
        }
        Ok(None)
    }
}

/// The `application/json` schema of a request body or response.
fn json_schema(doc: &str, body: &Value) -> Option<SchemaAt> {
    body.pointer("/content/application~1json/schema")
        .map(|schema| SchemaAt {
            doc: doc.to_string(),
            schema: schema.clone(),
        })
}

/// `file` relative to the directory of document `base`, normalised.
pub fn join(base: &str, file: &str) -> String {
    let mut parts: Vec<&str> = base.split('/').collect();
    parts.pop();
    for part in file.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn load_errors(text: &str) -> Result<Vec<ErrorEntry>, String> {
    let table: toml::Table = toml::from_str(text).map_err(|e| format!("parsing {ERRORS}: {e}"))?;
    let entries = table
        .get("error")
        .and_then(toml::Value::as_array)
        .ok_or(format!("{ERRORS}: no [[error]] entries"))?;
    let mut errors = Vec::new();
    for entry in entries {
        let num = entry.get("num").and_then(toml::Value::as_integer);
        let code = entry.get("code").and_then(toml::Value::as_str);
        let (Some(num), Some(code)) = (num, code) else {
            return Err(format!("{ERRORS}: an [[error]] lacks num or code"));
        };
        let num =
            u16::try_from(num).map_err(|_| format!("{ERRORS}: {code}: num {num} is not a u16"))?;
        let http = match entry.get("http") {
            None => None,
            Some(http) => Some(
                http.as_integer()
                    .and_then(|h| u16::try_from(h).ok())
                    .ok_or(format!("{ERRORS}: {code}: http is not a u16"))?,
            ),
        };
        errors.push(ErrorEntry {
            num,
            code: code.to_string(),
            http,
        });
    }
    errors.sort_by_key(|e| e.num);
    let mut seen = std::collections::BTreeSet::new();
    for e in &errors {
        if !seen.insert(e.num.to_string()) || !seen.insert(e.code.clone()) {
            return Err(format!(
                "{ERRORS}: {} ({}) repeats a num or code",
                e.code, e.num
            ));
        }
    }
    Ok(errors)
}

//! `evidence/<unit>/summary.json` = `{unit, commit, image_digests[], pass,
//! numbers{}}` (04-lld/03-w3.md §1.3).

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::gate::GateReport;

/// One unit's evidence summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub unit: String,
    pub commit: String,
    pub image_digests: Vec<String>,
    pub pass: bool,
    pub numbers: BTreeMap<String, u64>,
}

impl Summary {
    /// `pass` is true only when there is at least one report and every
    /// report passes. Numbers per report: `<path>_n`, `_incomplete`,
    /// `_p50_ms`, `_p95_ms`, `_p99_ms`, `_p99_indicative` (0/1), `_max_ms`.
    pub fn from_reports(
        unit: &str,
        commit: &str,
        image_digests: &[String],
        reports: &[GateReport],
    ) -> Self {
        let mut numbers = BTreeMap::new();
        for r in reports {
            let p = r.path.as_str();
            let mut put = |k: &str, v: u64| {
                numbers.insert(format!("{p}_{k}"), v);
            };
            put("n", r.n as u64);
            put("incomplete", r.incomplete as u64);
            put("p99_indicative", u64::from(r.p99_indicative));
            for (k, v) in [
                ("p50_ms", r.p50_ms()),
                ("p95_ms", r.p95_ms()),
                ("p99_ms", r.p99_us.map(super::stats::ms_ceil)),
                ("max_ms", r.max_ms()),
            ] {
                if let Some(v) = v {
                    put(k, v);
                }
            }
        }
        Self {
            unit: unit.to_string(),
            commit: commit.to_string(),
            image_digests: image_digests.to_vec(),
            pass: !reports.is_empty() && reports.iter().all(GateReport::pass),
            numbers,
        }
    }

    pub fn to_json(&self) -> String {
        let numbers: Map<String, Value> = self
            .numbers
            .iter()
            .map(|(k, v)| (k.clone(), Value::from(*v)))
            .collect();
        let mut obj = Map::new();
        obj.insert("unit".into(), Value::from(self.unit.as_str()));
        obj.insert("commit".into(), Value::from(self.commit.as_str()));
        obj.insert(
            "image_digests".into(),
            Value::Array(self.image_digests.iter().map(|d| Value::from(d.as_str())).collect()),
        );
        obj.insert("pass".into(), Value::Bool(self.pass));
        obj.insert("numbers".into(), Value::Object(numbers));
        Value::Object(obj).to_string()
    }
}

fn is_lower_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// `[name@]sha256:<64 lowercase hex>`.
fn is_digest(s: &str) -> bool {
    let tail = s.rsplit_once('@').map_or(s, |(_, d)| d);
    tail.strip_prefix("sha256:").is_some_and(|h| is_lower_hex(h, 64))
}

/// Checks a `summary.json` text: the five keys with their types, `unit`
/// equal to `unit`, `commit` 40 lowercase hex, at least one
/// `[name@]sha256:<64 hex>` digest, and every key in `required_numbers`
/// present as a non-negative integer. Returns every problem found.
pub fn check_summary(json: &str, unit: &str, required_numbers: &[&str]) -> Result<(), Vec<String>> {
    let v: Value = serde_json::from_str(json).map_err(|e| vec![format!("not JSON: {e}")])?;
    let Some(obj) = v.as_object() else {
        return Err(vec!["top level is not an object".into()]);
    };
    let mut errs = Vec::new();
    match obj.get("unit").and_then(Value::as_str) {
        Some(u) if u == unit => {}
        Some(u) => errs.push(format!("unit {u:?}, want {unit:?}")),
        None => errs.push("unit: missing or not a string".into()),
    }
    match obj.get("commit").and_then(Value::as_str) {
        Some(c) if is_lower_hex(c, 40) => {}
        Some(c) => errs.push(format!("commit {c:?} is not 40 lowercase hex")),
        None => errs.push("commit: missing or not a string".into()),
    }
    match obj.get("image_digests").and_then(Value::as_array) {
        Some(ds) if ds.is_empty() => errs.push("image_digests is empty".into()),
        Some(ds) => {
            for d in ds {
                if !d.as_str().is_some_and(is_digest) {
                    errs.push(format!("image digest {d} is not [name@]sha256:<64 hex>"));
                }
            }
        }
        None => errs.push("image_digests: missing or not an array".into()),
    }
    if !obj.get("pass").is_some_and(Value::is_boolean) {
        errs.push("pass: missing or not a boolean".into());
    }
    match obj.get("numbers").and_then(Value::as_object) {
        Some(nums) => {
            for (k, n) in nums {
                if n.as_u64().is_none() {
                    errs.push(format!("numbers.{k} = {n} is not a non-negative integer"));
                }
            }
            for k in required_numbers {
                if !nums.contains_key(*k) {
                    errs.push(format!("numbers.{k} missing"));
                }
            }
        }
        None => errs.push("numbers: missing or not an object".into()),
    }
    if errs.is_empty() { Ok(()) } else { Err(errs) }
}

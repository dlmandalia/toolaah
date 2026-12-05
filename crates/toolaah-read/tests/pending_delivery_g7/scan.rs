//! R5: no row-lock clause in the report's read path (data.md §5). R6 checks the same at runtime.

use std::fs;
use std::path::{Path, PathBuf};

/// Row-lock clauses, lowercase, single-spaced.
const CLAUSES: [&str; 4] = [
    "for share",
    "for update",
    "for no key update",
    "for key share",
];

/// The report module and the CR-056 adapter that runs its statements.
const DIRS: [&str; 2] = ["src/pending_delivery", "src/pg"];

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display())) {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

pub fn r5_no_row_lock_clause() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut all = Vec::new();
    for d in DIRS {
        files(&root.join(d), &mut all);
    }
    assert!(
        all.iter()
            .any(|p| p.ends_with("pending_delivery/report.sql")),
        "report.sql scanned"
    );
    for path in all {
        let text = fs::read_to_string(&path).unwrap();
        // Lowercase with whitespace runs (newlines included) collapsed to one space.
        let flat = text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        for clause in CLAUSES {
            assert!(
                !flat.contains(clause),
                "{} contains `{clause}`",
                path.display()
            );
        }
    }
}

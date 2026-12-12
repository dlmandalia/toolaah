//! M38 toolaah-notes: CN/DN notes and qty-cut settle (03-hld-modules §2, ADR-020).
//!
//! Crate rules (04-lld/05-delta-v027-notes.md §1): no M08 tax crate and no `Tax` port
//! (B6, FR-129), no floats: money is `i64` paise, qty 1e-4, i128 intermediates.
//!
//! Modules are registered by `build.rs`: add `src/<unit>/mod.rs` or
//! `src/<name>.rs` and edit nothing here.
#![forbid(unsafe_code)]
#![deny(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::float_arithmetic
)]

// CR-002: link contract crates on W0 stubs until feature units use them.
use toolaah_ports as _;
use toolaah_types as _;
include!(concat!(env!("OUT_DIR"), "/mods.rs"));

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    fn manifest_dir() -> PathBuf {
        // Runtime path: a shared CARGO_TARGET_DIR can reuse a test binary built in another
        // worktree, so env!("CARGO_MANIFEST_DIR") may point at a stale directory (ADR-024 R9).
        std::env::var_os("CARGO_MANIFEST_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
    }

    fn read(rel: &str) -> Result<String, String> {
        let path = manifest_dir().join(rel);
        fs::read_to_string(&path)
            .map(|text| text.replace('\r', ""))
            .map_err(|e| format!("{}: {e}", path.display()))
    }

    #[test]
    fn notes_crate_and_0200_0201_apply() -> Result<(), String> {
        let note_sql = read("../../contracts/sql/0200_note.sql")?;
        let do_sql = read("../../contracts/sql/0201_do_number.sql")?;
        for table in [
            "create table settlement",
            "create table note ",
            "create table note_number",
        ] {
            assert!(note_sql.contains(table), "0200_note.sql lacks [{table}]");
        }
        assert!(
            do_sql.contains("create table do_number"),
            "0201_do_number.sql lacks do_number"
        );

        // The M38 bench is pre-declared behind a feature until U3.24 adds its body.
        let manifest = read("Cargo.toml")?;
        assert!(
            manifest.contains("name = \"settle\""),
            "Cargo.toml lacks the settle bench"
        );
        assert!(
            manifest.contains("required-features = [\"bench\"]"),
            "bench lacks required-features"
        );
        assert!(
            !manifest.contains(concat!("toolaah", "-tax")),
            "M38 must not depend on M08"
        );

        // [dependencies] is the two contract crates plus the CR-051 / CR-122 `postgres` feature deps.
        let lines: Vec<&str> = manifest
            .split("\n[")
            .find(|s| s.starts_with("dependencies]"))
            .map(|s| s.lines().skip(1).filter(|l| !l.trim().is_empty()).collect())
            .unwrap_or_default();
        let deps: Vec<&str> = lines
            .iter()
            .filter_map(|l| l.split('=').next())
            .map(str::trim)
            .collect();
        assert_eq!(
            deps,
            [
                "toolaah-ports",
                "toolaah-types",
                "sqlx",
                "serde_json",
                "toolaah-trade",
                "toolaah-ledger",
                "bumpalo"
            ]
        );
        for dep in [
            "sqlx",
            "serde_json",
            "toolaah-trade",
            "toolaah-ledger",
            "bumpalo",
        ] {
            assert!(
                lines
                    .iter()
                    .any(|l| l.starts_with(&format!("{dep} =")) && l.contains("optional = true")),
                "{dep} must be optional = true (CR-051 / CR-122 `postgres` feature)"
            );
        }
        Ok(())
    }
}

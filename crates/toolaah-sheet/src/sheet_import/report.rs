//! The U4.02 reconciliation report, as `<prefix>.md` and `<prefix>.json`.
//!
//! kg totals are integers of 1e-8 g (`qty` at 1e-4 of the base unit times `unit.to_gram` at
//! 1e-4 g) and print as kg with 11 decimal places. Every count and total must match exactly. Party
//! data appears only as `party_code`; the report never holds a password or a connection string.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::args::Mode;
use super::input::Rejection;

/// 1e-8 g per kg.
const E8G_PER_KG: i128 = 100_000_000_000;

/// One input file in the report header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputFile {
    /// `parties`, `contacts`, `vaults` or `bookings`.
    pub entity: &'static str,
    /// The file name.
    pub file: String,
    /// Lowercase hex SHA-256 of the file.
    pub sha256: String,
}

/// Row counts of one entity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EntityCounts {
    /// Rows in the input.
    pub source: u64,
    /// Rows this run wrote.
    pub created: u64,
    /// Rows already imported with the same content.
    pub skipped: u64,
    /// Import keys in the DB for this input's row keys, counted in the txn after the import.
    pub db: u64,
}

/// Booking rows and kg of one commodity or one (party_code, commodity).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Group {
    /// Rows in the export.
    pub source_rows: u64,
    /// Trades the import keys point to.
    pub db_rows: u64,
    /// Export qty in 1e-8 g.
    pub source_e8g: i128,
    /// Trade qty in 1e-8 g.
    pub db_e8g: i128,
}

/// One count or total that differs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mismatch {
    /// What was compared, e.g. `parties` or `bookings party P1 commodity gold`.
    pub scope: String,
    /// The compared figure.
    pub field: &'static str,
    /// The source value.
    pub source: String,
    /// The DB value.
    pub db: String,
}

/// The outcome of a run that reached the database.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunResult {
    /// No rejected row and every total matches.
    Ok,
    /// One or more rows rejected.
    Rejected,
    /// A count or total differs.
    Mismatch,
}

impl RunResult {
    /// `ok`, `rejected` or `mismatch`.
    pub fn as_str(self) -> &'static str {
        match self {
            RunResult::Ok => "ok",
            RunResult::Rejected => "rejected",
            RunResult::Mismatch => "mismatch",
        }
    }
}

/// The reconciliation report of one run.
#[derive(Clone, Debug)]
pub struct Report {
    /// Dry run or apply.
    pub mode: Mode,
    /// Whether the txn committed.
    pub committed: bool,
    /// The input files.
    pub inputs: Vec<InputFile>,
    /// `parties.csv` rows.
    pub parties: EntityCounts,
    /// `contacts.csv` rows.
    pub contacts: EntityCounts,
    /// `vaults.csv` rows.
    pub vaults: EntityCounts,
    /// Export rows with a booking.
    pub bookings: EntityCounts,
    /// Export rows with old excess (FR-87 notes).
    pub old_excess: EntityCounts,
    /// Bookings per (party_code, commodity code).
    pub by_party_commodity: BTreeMap<(String, String), Group>,
    /// Rejected rows.
    pub rejected: Vec<Rejection>,
    /// Counts and totals that differ.
    pub mismatches: Vec<Mismatch>,
}

/// `e8g` (1e-8 g) as kg with 11 decimal places.
pub fn kg(e8g: i128) -> String {
    let sign = if e8g < 0 { "-" } else { "" };
    let abs = e8g.unsigned_abs();
    let unit = E8G_PER_KG.unsigned_abs();
    format!("{sign}{}.{:011}", abs / unit, abs % unit)
}

impl Report {
    /// An empty report for `mode` over `inputs`.
    pub fn new(mode: Mode, inputs: Vec<InputFile>) -> Report {
        Report {
            mode,
            committed: false,
            inputs,
            parties: EntityCounts::default(),
            contacts: EntityCounts::default(),
            vaults: EntityCounts::default(),
            bookings: EntityCounts::default(),
            old_excess: EntityCounts::default(),
            by_party_commodity: BTreeMap::new(),
            rejected: Vec::new(),
            mismatches: Vec::new(),
        }
    }

    fn entities(&self) -> [(&'static str, EntityCounts); 5] {
        [
            ("parties", self.parties),
            ("contacts", self.contacts),
            ("vaults", self.vaults),
            ("bookings", self.bookings),
            ("old_excess_notes", self.old_excess),
        ]
    }

    /// Bookings per commodity, summed from the per-party groups.
    pub fn by_commodity(&self) -> BTreeMap<String, Group> {
        let mut out: BTreeMap<String, Group> = BTreeMap::new();
        for ((_, commodity), g) in &self.by_party_commodity {
            let sum = out.entry(commodity.clone()).or_default();
            sum.source_rows += g.source_rows;
            sum.db_rows += g.db_rows;
            sum.source_e8g += g.source_e8g;
            sum.db_e8g += g.db_e8g;
        }
        out
    }

    /// Compares every count and total and records each difference in `mismatches`.
    pub fn reconcile(&mut self) {
        let mut found = Vec::new();
        for (name, c) in self.entities() {
            if c.db != c.source {
                found.push(Mismatch {
                    scope: name.to_owned(),
                    field: "db_rows",
                    source: c.source.to_string(),
                    db: c.db.to_string(),
                });
            }
            if c.created + c.skipped != c.source {
                found.push(Mismatch {
                    scope: name.to_owned(),
                    field: "created_plus_skipped",
                    source: c.source.to_string(),
                    db: (c.created + c.skipped).to_string(),
                });
            }
        }
        let groups = self
            .by_commodity()
            .into_iter()
            .map(|(c, g)| (format!("bookings commodity {c}"), g))
            .chain(
                self.by_party_commodity
                    .iter()
                    .map(|((p, c), g)| (format!("bookings party {p} commodity {c}"), *g)),
            );
        for (scope, g) in groups {
            if g.source_rows != g.db_rows {
                found.push(Mismatch {
                    scope: scope.clone(),
                    field: "rows",
                    source: g.source_rows.to_string(),
                    db: g.db_rows.to_string(),
                });
            }
            if g.source_e8g != g.db_e8g {
                found.push(Mismatch {
                    scope,
                    field: "kg",
                    source: kg(g.source_e8g),
                    db: kg(g.db_e8g),
                });
            }
        }
        self.mismatches = found;
    }

    /// `Rejected` when any row is rejected, else `Mismatch` when anything differs, else `Ok`.
    pub fn result(&self) -> RunResult {
        if !self.rejected.is_empty() {
            RunResult::Rejected
        } else if !self.mismatches.is_empty() {
            RunResult::Mismatch
        } else {
            RunResult::Ok
        }
    }

    /// The process exit code for this report: 0, 4 or 5.
    pub fn exit_code(&self) -> u8 {
        match self.result() {
            RunResult::Ok => super::EXIT_OK,
            RunResult::Rejected => super::EXIT_REJECTED,
            RunResult::Mismatch => super::EXIT_MISMATCH,
        }
    }

    /// The JSON report.
    pub fn to_json(&self) -> Value {
        let group = |party: Option<&str>, commodity: &str, g: &Group| {
            let mut v = serde_json::Map::new();
            if let Some(p) = party {
                v.insert("party_code".to_owned(), json!(p));
            }
            v.insert("commodity".to_owned(), json!(commodity));
            v.insert("source_rows".to_owned(), json!(g.source_rows));
            v.insert("db_rows".to_owned(), json!(g.db_rows));
            v.insert("source_kg".to_owned(), json!(kg(g.source_e8g)));
            v.insert("db_kg".to_owned(), json!(kg(g.db_e8g)));
            Value::Object(v)
        };
        let mut entities = serde_json::Map::new();
        for (name, c) in self.entities() {
            entities.insert(
                name.to_owned(),
                json!({"source": c.source, "created": c.created, "skipped": c.skipped, "db": c.db}),
            );
        }
        let by_commodity: Vec<Value> = self
            .by_commodity()
            .iter()
            .map(|(c, g)| group(None, c, g))
            .collect();
        let by_party: Vec<Value> = self
            .by_party_commodity
            .iter()
            .map(|((p, c), g)| group(Some(p), c, g))
            .collect();
        json!({
            "tool": "sheet_import",
            "mode": self.mode.as_str(),
            "committed": self.committed,
            "result": self.result().as_str(),
            "inputs": self.inputs.iter().map(|f| json!({
                "entity": f.entity,
                "file": f.file,
                "sha256": f.sha256,
            })).collect::<Vec<_>>(),
            "entities": entities,
            "bookings_by_commodity": by_commodity,
            "bookings_by_party_commodity": by_party,
            "rejected": self.rejected.iter().map(|r| json!({
                "file": r.file,
                "record": r.record,
                "row_key": r.row_key,
                "field": r.field,
                "code": r.code.num(),
                "name": r.code.as_str(),
                "detail": r.detail,
            })).collect::<Vec<_>>(),
            "mismatches": self.mismatches.iter().map(|m| json!({
                "scope": m.scope,
                "field": m.field,
                "source": m.source,
                "db": m.db,
            })).collect::<Vec<_>>(),
        })
    }

    /// The markdown report: the same content as the JSON.
    pub fn to_markdown(&self) -> String {
        let mut md = String::new();
        let cell = |s: &str| s.replace('|', "\\|").replace(['\r', '\n'], " ");
        let _ = writeln!(md, "# sheet_import reconciliation report\n");
        let _ = writeln!(md, "- mode: `{}`", self.mode.as_str());
        let _ = writeln!(md, "- committed: `{}`", self.committed);
        let _ = writeln!(md, "- result: `{}`\n", self.result().as_str());
        let _ = writeln!(md, "## Inputs\n\n| entity | file | sha256 |\n|---|---|---|");
        for f in &self.inputs {
            let _ = writeln!(md, "| {} | {} | `{}` |", f.entity, cell(&f.file), f.sha256);
        }
        let _ = writeln!(
            md,
            "\n## Rows\n\n| entity | source | created | skipped | db |\n|---|---:|---:|---:|---:|"
        );
        for (name, c) in self.entities() {
            let _ = writeln!(
                md,
                "| {name} | {} | {} | {} | {} |",
                c.source, c.created, c.skipped, c.db
            );
        }
        let head = "| source rows | db rows | source kg | db kg |";
        let _ = writeln!(
            md,
            "\n## Bookings per commodity\n\n| commodity {head}\n|---|---:|---:|---:|---:|"
        );
        for (c, g) in self.by_commodity() {
            let _ = writeln!(md, "| {} | {} |", cell(&c), group_cells(&g));
        }
        let _ = writeln!(
            md,
            "\n## Bookings per party and commodity\n\n| party_code | commodity {head}\n\
             |---|---|---:|---:|---:|---:|"
        );
        for ((p, c), g) in &self.by_party_commodity {
            let _ = writeln!(md, "| {} | {} | {} |", cell(p), cell(c), group_cells(g));
        }
        let _ = writeln!(
            md,
            "\n## Rejected ({})\n\n| file | record | row_key | field | code | detail |\n\
             |---|---:|---|---|---|---|",
            self.rejected.len()
        );
        for r in &self.rejected {
            let _ = writeln!(
                md,
                "| {} | {} | {} | {} | {} {} | {} |",
                cell(&r.file),
                r.record,
                cell(&r.row_key),
                cell(&r.field),
                r.code.num(),
                r.code.as_str(),
                cell(&r.detail)
            );
        }
        let _ = writeln!(
            md,
            "\n## Mismatches ({})\n\n| scope | field | source | db |\n|---|---|---|---|",
            self.mismatches.len()
        );
        for m in &self.mismatches {
            let _ = writeln!(
                md,
                "| {} | {} | {} | {} |",
                cell(&m.scope),
                m.field,
                m.source,
                m.db
            );
        }
        md
    }

    /// Writes `<prefix>.md` and `<prefix>.json`.
    pub fn write(&self, prefix: &Path) -> io::Result<()> {
        let with = |ext: &str| {
            let mut p = prefix.as_os_str().to_owned();
            p.push(ext);
            PathBuf::from(p)
        };
        let json = serde_json::to_string_pretty(&self.to_json()).map_err(io::Error::other)?;
        fs::write(with(".json"), format!("{json}\n"))?;
        fs::write(with(".md"), self.to_markdown())
    }
}

fn group_cells(g: &Group) -> String {
    format!(
        "{} | {} | {} | {}",
        g.source_rows,
        g.db_rows,
        kg(g.source_e8g),
        kg(g.db_e8g)
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use toolaah_ports::ErrorCode;

    use super::*;

    fn counts(n: u64) -> EntityCounts {
        EntityCounts {
            source: n,
            created: n,
            skipped: 0,
            db: n,
        }
    }

    fn matched() -> Report {
        let mut r = Report::new(Mode::Apply, Vec::new());
        r.parties = counts(2);
        r.bookings = counts(2);
        // 30.5 kg silver (qty 305000 at 1e-4 kg, to_gram 10_000_000) and 10.1234 g gold.
        let silver = 305_000_i128 * 10_000_000;
        let gold = 101_234_i128 * 10_000;
        for (p, c, e8g) in [("P1", "silver", silver), ("P1", "gold", gold)] {
            r.by_party_commodity.insert(
                (p.to_owned(), c.to_owned()),
                Group {
                    source_rows: 1,
                    db_rows: 1,
                    source_e8g: e8g,
                    db_e8g: e8g,
                },
            );
        }
        r
    }

    #[test]
    fn kg_arithmetic() {
        assert_eq!(kg(305_000 * 10_000_000), "30.50000000000");
        assert_eq!(kg(101_234 * 10_000), "0.01012340000");
        assert_eq!(kg(1), "0.00000000001");
        assert_eq!(kg(0), "0.00000000000");
        assert_eq!(kg(E8G_PER_KG * 20_000), "20000.00000000000");
        assert_eq!(kg(-1), "-0.00000000001");
    }

    #[test]
    fn reconcile_exact_match_is_ok() {
        let mut r = matched();
        r.reconcile();
        assert!(r.mismatches.is_empty(), "{:?}", r.mismatches);
        assert_eq!(r.result(), RunResult::Ok);
        assert_eq!(r.exit_code(), 0);
        let by = r.by_commodity();
        assert_eq!(by["silver"].source_e8g, 3_050_000_000_000);
    }

    #[test]
    fn reconcile_one_unit_off_is_a_mismatch() {
        let mut r = matched();
        r.by_party_commodity
            .get_mut(&("P1".to_owned(), "gold".to_owned()))
            .unwrap()
            .db_e8g += 1;
        r.reconcile();
        assert_eq!(r.result(), RunResult::Mismatch);
        assert_eq!(r.exit_code(), 5);
        assert_eq!(r.mismatches.len(), 2);
        assert_eq!(r.mismatches[0].scope, "bookings commodity gold");
        assert_eq!(r.mismatches[1].field, "kg");
        assert_eq!(r.mismatches[1].source, "0.01012340000");
        assert_eq!(r.mismatches[1].db, "0.01012340001");

        let mut r = matched();
        r.parties.db = 1;
        r.reconcile();
        assert_eq!(r.mismatches.len(), 1);
        assert_eq!(r.mismatches[0].field, "db_rows");

        let mut r = matched();
        r.bookings.skipped = 1;
        r.reconcile();
        assert_eq!(r.mismatches[0].field, "created_plus_skipped");
    }

    #[test]
    fn rejected_wins_and_json_has_the_named_keys() {
        let mut r = matched();
        r.rejected.push(Rejection {
            file: "bookings.csv".to_owned(),
            record: 3,
            row_key: "T!3".to_owned(),
            field: "party".to_owned(),
            code: ErrorCode::NotFound,
            detail: "no party matches".to_owned(),
        });
        r.reconcile();
        assert_eq!(r.result(), RunResult::Rejected);
        assert_eq!(r.exit_code(), 4);
        let j = r.to_json();
        assert_eq!(j["mode"], "apply");
        assert_eq!(j["committed"], false);
        assert_eq!(j["result"], "rejected");
        assert_eq!(j["rejected"][0]["code"], 1003);
        assert_eq!(j["rejected"][0]["name"], "NOT_FOUND");
        assert_eq!(j["entities"]["parties"]["created"], 2);
        assert_eq!(
            j["bookings_by_party_commodity"][1]["source_kg"],
            "30.50000000000"
        );
        let md = r.to_markdown();
        assert!(md.contains("| T!3 | party | 1003 NOT_FOUND |"), "{md}");
    }
}

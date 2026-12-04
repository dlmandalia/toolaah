//! U3.23 models of the M38 settle / notes races (04-lld/05-delta-v027-txn.md §2, §4;
//! 04-lld/05-delta-v027-layout.md §2). Abstract: no dependency on `crates/**` or `contracts/**`.
//!
//! - [`c2`]: G1, the C-2 new-ask txn (fence -> Q series -> CAS old ask -> insert).
//! - [`handover`]: G2, handover (`trade FOR SHARE` + recheck) against a live cut.
//! - [`edit`]: G11 and G11-R, `-Rn` edits of one vN under the note lock and the partial unique.
//!
//! Every model has its broken variants as a flag on the same model type. Locks are row locks held
//! to COMMIT; a txn's writes become visible at COMMIT, and rollback drops them.

use std::fmt;
use std::hash::Hash;

use stateright::{Checker, Model, Path};

pub mod c2;
pub mod edit;
pub mod handover;

/// One violated property and the action path that reaches it.
pub struct Violation {
    pub property: &'static str,
    pub path: Vec<String>,
    pub last_state: String,
}

/// One checker run of one model configuration and variant.
pub struct Report {
    pub model: &'static str,
    pub config: &'static str,
    pub variant: &'static str,
    pub properties: Vec<&'static str>,
    pub unique_states: usize,
    pub violations: Vec<Violation>,
}

impl Report {
    pub fn passed(&self) -> bool {
        self.violations.is_empty()
    }

    pub fn violated(&self, property: &str) -> bool {
        self.violations.iter().any(|v| v.property == property)
    }

    pub fn title(&self) -> String {
        format!("{}/{} variant {}", self.model, self.config, self.variant)
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let verdict = if self.passed() { "PASS" } else { "FAIL" };
        writeln!(
            f,
            "== {} : {verdict} (explored unique states {})",
            self.title(),
            self.unique_states
        )?;
        for p in &self.properties {
            match self.violations.iter().find(|v| v.property == *p) {
                Some(v) => {
                    writeln!(f, "  [{p}] VIOLATED, counterexample:")?;
                    for (i, a) in v.path.iter().enumerate() {
                        writeln!(f, "    {:>2}. {a}", i + 1)?;
                    }
                    writeln!(f, "    state: {}", v.last_state)?;
                }
                None => writeln!(f, "  [{p}] holds")?,
            }
        }
        Ok(())
    }
}

/// Exhaustive BFS over the bounded space; every `always` property is reported with a path.
pub fn run<M>(model: M, name: &'static str, config: &'static str, variant: &'static str) -> Report
where
    M: Model + Send + Sync + 'static,
    M::State: Hash + Send + Sync + Clone + PartialEq + fmt::Debug + 'static,
    M::Action: Clone + PartialEq + fmt::Debug,
{
    let properties = model.properties().iter().map(|p| p.name).collect();
    let checker = model.checker().spawn_bfs().join();
    let mut violations: Vec<Violation> = checker
        .discoveries()
        .into_iter()
        .map(
            |(property, path): (&'static str, Path<M::State, M::Action>)| {
                let last_state = format!("{:?}", path.last_state());
                Violation {
                    property,
                    path: path
                        .into_actions()
                        .iter()
                        .map(|a| format!("{a:?}"))
                        .collect(),
                    last_state,
                }
            },
        )
        .collect();
    violations.sort_by_key(|v| v.property);
    Report {
        model: name,
        config,
        variant,
        properties,
        unique_states: checker.unique_state_count(),
        violations,
    }
}

/// G1 C-2 model.
pub fn check_c2(variant: c2::Variant) -> Report {
    run(
        c2::C2Model { variant },
        "c2",
        "two-workers+series-then-ask-txn",
        variant.name(),
    )
}

/// G2 handover-vs-cut model.
pub fn check_handover(variant: handover::Variant) -> Report {
    run(
        handover::HandoverModel { variant },
        "handover",
        "one-settle+one-handover",
        variant.name(),
    )
}

/// G11 (two editors) and G11-R (one editor) edit model.
pub fn check_edit(variant: edit::Variant) -> Vec<Report> {
    vec![
        run(
            edit::EditModel {
                variant,
                editors: 1,
            },
            "edit",
            "one-editor",
            variant.name(),
        ),
        run(
            edit::EditModel {
                variant,
                editors: 2,
            },
            "edit",
            "two-editors",
            variant.name(),
        ),
    ]
}

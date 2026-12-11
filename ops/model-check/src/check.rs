//! Runs a model to completion (BFS) and collects the result of every property.

use std::collections::BTreeSet;
use std::fmt;
use std::fmt::Debug;
use std::hash::Hash;

use stateright::{Checker, Expectation, HasDiscoveries, Model, Path};

/// Something a model reports about itself for the runner and the tests.
pub trait Described {
    fn label(&self) -> String;

    /// Checker threads. Small models use one, so BFS returns a shortest path.
    fn threads(&self) -> usize {
        std::thread::available_parallelism().map_or(1, |n| n.get())
    }
}

/// One property discovery: the property name and the printed path.
#[derive(Debug, Clone)]
pub struct Discovery {
    pub property: &'static str,
    pub trace: String,
}

/// The result of one full model-check run.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub label: String,
    pub unique_states: usize,
    pub max_depth: usize,
    /// `always` properties with a counterexample.
    pub violations: Vec<Discovery>,
    /// `sometimes` properties with an example (a witness).
    pub witnesses: Vec<Discovery>,
    /// `sometimes` properties the model declares as expected but never reached.
    pub missing_witnesses: Vec<&'static str>,
    /// `sometimes` properties not reached and not required (e.g. data loss under `vps`).
    pub unreached: Vec<&'static str>,
    /// `always` properties that held over the whole state space.
    pub held: Vec<&'static str>,
    /// Properties left open because a broken run stopped at its first counterexample.
    pub unchecked: Vec<&'static str>,
}

impl Outcome {
    /// True when every `always` property held and every `sometimes` witness was found.
    pub fn passed(&self) -> bool {
        self.violations.is_empty() && self.missing_witnesses.is_empty()
    }

    pub fn counterexample(&self, property: &str) -> Option<&str> {
        self.violations
            .iter()
            .find(|d| d.property == property)
            .map(|d| d.trace.as_str())
    }

    pub fn witness(&self, property: &str) -> Option<&str> {
        self.witnesses
            .iter()
            .find(|d| d.property == property)
            .map(|d| d.trace.as_str())
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let verdict = if self.passed() { "PASS" } else { "FAIL" };
        writeln!(
            f,
            "== {} : {verdict} (unique states {}, max depth {})",
            self.label, self.unique_states, self.max_depth
        )?;
        for p in &self.held {
            writeln!(f, "  always    {p}: holds")?;
        }
        for p in &self.unchecked {
            writeln!(
                f,
                "  {p}: not decided (run stopped at the first counterexample)"
            )?;
        }
        for d in &self.witnesses {
            // Non-vacuity witnesses print their name only; other examples print the path.
            if d.property.starts_with("witness:") {
                writeln!(f, "  sometimes {}: reachable", d.property)?;
            } else {
                writeln!(f, "  sometimes {}: reachable, example:", d.property)?;
                write!(f, "{}", d.trace)?;
            }
        }
        for p in &self.unreached {
            writeln!(f, "  sometimes {p}: not reachable")?;
        }
        for p in &self.missing_witnesses {
            writeln!(f, "  sometimes {p}: NOT reachable (expected a witness)")?;
        }
        for d in &self.violations {
            writeln!(f, "  always    {}: VIOLATED, counterexample:", d.property)?;
            write!(f, "{}", d.trace)?;
        }
        Ok(())
    }
}

/// What a run of this model must show.
pub trait Expectations: Model {
    /// `sometimes` properties that must be reachable for the run to pass.
    /// Properties not listed are reported but not required.
    fn expected_witnesses(&self) -> Vec<&'static str>;

    /// Broken variants: stop at the first counterexample to one of these
    /// properties instead of exploring the whole state space.
    fn stop_on(&self) -> Vec<&'static str> {
        Vec::new()
    }
}

fn render<M>(path: Path<M::State, M::Action>) -> String
where
    M: Model,
    M::State: Debug,
    M::Action: Debug,
{
    let steps = path.into_vec();
    let mut out = String::new();
    for (i, (_, action)) in steps.iter().enumerate() {
        if let Some(action) = action {
            out.push_str(&format!("    {:>2}. {action:?}\n", i + 1));
        }
    }
    if let Some((last, _)) = steps.last() {
        out.push_str(&format!("    final state: {last:?}\n"));
    }
    out
}

/// BFS over the model's bounded state space: exhaustive for correct variants,
/// stopping at the first targeted counterexample for broken ones.
pub fn check<M>(model: M) -> Outcome
where
    M: Model + Described + Expectations + Send + Sync + 'static,
    M::State: Debug + Clone + Hash + PartialEq + Send + Sync + 'static,
    M::Action: Debug + Clone + PartialEq,
{
    let label = model.label();
    let threads = model.threads();
    let stop_on: BTreeSet<&'static str> = model.stop_on().into_iter().collect();
    let mut builder = model.checker().threads(threads);
    if !stop_on.is_empty() {
        builder = builder.finish_when(HasDiscoveries::AnyOf(stop_on.clone()));
    }
    let checker = builder.spawn_bfs().join();
    let model = checker.model();
    let expected = model.expected_witnesses();
    let mut discoveries = checker.discoveries();
    let stopped_early = stop_on.iter().any(|p| discoveries.contains_key(p));
    let mut out = Outcome {
        label,
        unique_states: checker.unique_state_count(),
        max_depth: checker.max_depth(),
        violations: Vec::new(),
        witnesses: Vec::new(),
        missing_witnesses: Vec::new(),
        unreached: Vec::new(),
        held: Vec::new(),
        unchecked: Vec::new(),
    };
    for p in model.properties() {
        let found = discoveries.remove(p.name);
        match (p.expectation, found) {
            (Expectation::Sometimes, Some(path)) => out.witnesses.push(Discovery {
                property: p.name,
                trace: render::<M>(path),
            }),
            (_, None) if stopped_early => out.unchecked.push(p.name),
            (Expectation::Sometimes, None) => {
                if expected.contains(&p.name) {
                    out.missing_witnesses.push(p.name);
                } else {
                    out.unreached.push(p.name);
                }
            }
            (_, Some(path)) => out.violations.push(Discovery {
                property: p.name,
                trace: render::<M>(path),
            }),
            (_, None) => out.held.push(p.name),
        }
    }
    out
}

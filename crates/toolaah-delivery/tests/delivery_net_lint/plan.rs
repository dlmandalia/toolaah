//! Txn plans: prefix, then exactly one arm, then suffix. A test-local copy of the
//! `toolaah_docs::invoice::TxnPlan` shape, which this crate cannot depend on.

/// One branch of a txn (match arm, early return, 23505 rollback).
#[derive(Clone, Debug)]
pub struct Arm {
    pub name: &'static str,
    pub steps: Vec<&'static str>,
}

/// One txn: `prefix`, then exactly one of `arms`, then `suffix`.
#[derive(Clone, Debug)]
pub struct TxnPlan {
    pub name: &'static str,
    pub prefix: Vec<&'static str>,
    pub arms: Vec<Arm>,
    pub suffix: Vec<&'static str>,
}

impl TxnPlan {
    /// The linear path for `arm`: prefix + that arm + suffix; `None` for an unknown arm.
    pub fn path(&self, arm: &str) -> Option<Vec<&'static str>> {
        let arm = self.arms.iter().find(|a| a.name == arm)?;
        Some(
            self.prefix
                .iter()
                .chain(&arm.steps)
                .chain(&self.suffix)
                .copied()
                .collect(),
        )
    }

    /// Every linear path, one per arm, with the arm name.
    pub fn paths(&self) -> Vec<(&'static str, Vec<&'static str>)> {
        self.arms
            .iter()
            .filter_map(|a| self.path(a.name).map(|p| (a.name, p)))
            .collect()
    }
}

/// An arm from step groups joined in order.
pub fn arm(name: &'static str, groups: &[&[&'static str]]) -> Arm {
    Arm {
        name,
        steps: groups.concat(),
    }
}

//! Exact-match `AliasMatcher` over a snapshot of `party_alias`
//! (04-lld/01-budgets-core.md M05: readers lock-free, `AMBIGUOUS` on 2+ hits).

use std::collections::HashMap;

use toolaah_ports::{AliasMatcher, Error, ErrorCode};
use toolaah_types::PartyId;

/// Normalises an alias: trim, collapse each Unicode whitespace run to one ASCII
/// space, Unicode lowercase. Used for stored aliases and input text alike.
/// Assumption pending a written rule (U1.8 normalisation rules).
pub fn normalize_alias(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Immutable alias index built once from a snapshot of `(alias, party)` pairs
/// (`contracts/sql/0002_party.sql` `party_alias`). Lookups take `&self` with no
/// lock (04-lld/01-budgets-core.md M05); a new alias set means a new matcher.
#[derive(Debug, Default)]
pub struct ExactAliasMatcher {
    by_alias: HashMap<String, Vec<PartyId>>,
}

impl ExactAliasMatcher {
    /// Builds the index from `(alias, party)` pairs; aliases are normalised with
    /// [`normalize_alias`] and repeats for one party count once
    /// (04-lld/01-budgets-core.md M05).
    pub fn new<I, A>(snapshot: I) -> ExactAliasMatcher
    where
        I: IntoIterator<Item = (A, PartyId)>,
        A: AsRef<str>,
    {
        let mut by_alias: HashMap<String, Vec<PartyId>> = HashMap::new();
        for (alias, id) in snapshot {
            let key = normalize_alias(alias.as_ref());
            if key.is_empty() {
                continue;
            }
            let ids = by_alias.entry(key).or_default();
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        ExactAliasMatcher { by_alias }
    }
}

impl AliasMatcher for ExactAliasMatcher {
    /// `None` if empty or unknown, the party on one hit, `AMBIGUOUS` with no ask
    /// on 2+ parties (04-lld/01-budgets-core.md M05).
    fn match_alias(&self, text: &str) -> Result<Option<PartyId>, Error> {
        match self.by_alias.get(&normalize_alias(text)).map(Vec::as_slice) {
            None | Some([]) => Ok(None),
            Some([id]) => Ok(Some(*id)),
            Some(_) => Err(Error::new(
                ErrorCode::Ambiguous,
                "alias matches more than one party",
            )),
        }
    }
}

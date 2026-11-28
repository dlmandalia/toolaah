//! Pure AI cost summary for NFR-7: one line per (provider, model), integer paise only.

use std::collections::BTreeMap;

use toolaah_ports::{AiAttemptRow, Error, ErrorCode, FieldErr};
use toolaah_types::Money;

/// Cost of one (provider, model) over a set of attempts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CostLine {
    /// `ai_attempt.provider`.
    pub provider: String,
    /// `ai_attempt.model`.
    pub model: String,
    /// Attempts, whatever their outcome.
    pub calls: u64,
    /// Attempts whose `cost_paise` is unknown (`None`); never counted as zero cost.
    pub calls_cost_unknown: u64,
    /// Sum of the known `tokens`.
    pub tokens_total: i64,
    /// Sum of the known `cost_paise`.
    pub cost_total: Money,
    /// `cost_total / (calls - calls_cost_unknown)`, floored; `None` when no cost is known.
    pub cost_per_call_paise: Option<i64>,
}

/// Sums `rows` per (provider, model), sorted by provider then model. Overflow is `INTERNAL`;
/// a negative `tokens` or `cost_paise` is `VALIDATION`.
pub fn cost_summary(rows: &[AiAttemptRow]) -> Result<Vec<CostLine>, Error> {
    let mut groups: BTreeMap<(&str, &str), CostLine> = BTreeMap::new();
    for (i, row) in rows.iter().enumerate() {
        let line = groups
            .entry((row.provider.as_str(), row.model.as_str()))
            .or_insert_with(|| CostLine {
                provider: row.provider.clone(),
                model: row.model.clone(),
                calls: 0,
                calls_cost_unknown: 0,
                tokens_total: 0,
                cost_total: Money::from_paise(0),
                cost_per_call_paise: None,
            });
        line.calls = line.calls.checked_add(1).ok_or_else(overflow)?;
        if let Some(tokens) = row.tokens {
            if tokens < 0 {
                return Err(negative(i, "tokens"));
            }
            line.tokens_total = line
                .tokens_total
                .checked_add(i64::from(tokens))
                .ok_or_else(overflow)?;
        }
        match row.cost_paise {
            Some(cost) if cost.paise() < 0 => return Err(negative(i, "cost_paise")),
            Some(cost) => {
                line.cost_total = line.cost_total.checked_add(cost).map_err(|_| overflow())?;
            }
            None => {
                line.calls_cost_unknown = line
                    .calls_cost_unknown
                    .checked_add(1)
                    .ok_or_else(overflow)?;
            }
        }
    }
    groups
        .into_values()
        .map(|mut line| {
            let known = line
                .calls
                .checked_sub(line.calls_cost_unknown)
                .ok_or_else(overflow)?;
            if known > 0 {
                let known = i64::try_from(known).map_err(|_| overflow())?;
                line.cost_per_call_paise = Some(
                    line.cost_total
                        .paise()
                        .checked_div(known)
                        .ok_or_else(overflow)?,
                );
            }
            Ok(line)
        })
        .collect()
}

fn overflow() -> Error {
    Error::new(ErrorCode::Internal, "ai cost summary overflow")
}

fn negative(i: usize, field: &str) -> Error {
    let mut err = Error::new(ErrorCode::Validation, "ai attempt has a negative amount");
    err.fields
        .push(FieldErr::new(format!("rows[{i}].{field}"), "non_negative"));
    err
}

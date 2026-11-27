# toolaah-types

M00 shared value types: `Money` (i64 paise), `Qty` (i64 at 1e-4 of a unit), `UnitFactor`
(`unit.to_gram` in 1e-4 g), exact unit conversion, rate-basis pricing, whole-rupee rounding,
typed ids and `Version`. `value_at_rate` returns `ExactMoney`, an exact `numer / denom` paise
amount that keeps sub-paise; only its `round_rupee` rounds, once, to the final whole rupee
(FR-45, owner decision 2026-11-27). Every operation uses checked integers: no float, no heap in the
conversion and pricing paths, no panic. Failures return the Copy enum `TypesError`.

Design sources: `03-hld-modules.md` (M00), `04-lld/00-contracts-db-domain.md` §1-§5,
`04-lld/00-contracts-db-ledger.md` §1, `04-lld/01-budgets-common.md` §1 and §4,
ADR-007 (no hardcoded units), PRD FR-39, FR-45, FR-77.

## Test

```
cargo test --manifest-path contracts/types/Cargo.toml
cargo clippy --manifest-path contracts/types/Cargo.toml --all-targets -- -D warnings
```

The tests in `tests/types_clock.rs` also check `contracts/hot-paths.toml` against
`03-hld-test.md` §1.

## Constraints

Std only: no dependencies of any kind, no `workspace = true` keys. There is no root Cargo
workspace yet, so the crate builds on its own with `--manifest-path`.

## U0.9 handover

Add `contracts/types` (and `contracts/clock`) as workspace members. The issue's
`cargo nextest run --workspace -E 'test(/types_clock/)'` then selects these tests.

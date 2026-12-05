# U2.00a defects: gaps found while adding the M05 Postgres stores

Base: origin/main 7724438 (U2.00p #496 merged). U2.00a edits only `crates/toolaah-party/src/pg/**`,
`crates/toolaah-party/tests/pg/**` and `evidence/U2.00a/**`. Each gap below is logged, not fixed.

| # | Gap | What is missing | Owner | Effect here |
|---|---|---|---|---|
| a | `contracts/sql/0207_dest_jid_banner.sql` not on main | `dest_jid` (04-lld/09-delta-v048-data.md §1: `jid text PK`, `class text NOT NULL CHECK (class IN ('lks_group','dipen_admin'))`, `allowlist_version int NOT NULL CHECK (allowlist_version >= 1)`) has no migration in `contracts/sql/`. | The unit landing 0207 | `PgJidReader::dest_class` runs `DEST_CLASS_SQL` unchanged, but `tests/pg/jid.rs` `pg_dest_class_listed_and_unlisted` creates `dest_jid` in its own test schema from the LLD DDL. Re-point it at 0207 when that lands. |
| b | Stale seam doc comments | `party_service/{mod,store}.rs`, `contacts/{mod,store}.rs`, `send_switch/{mod,store}.rs`, `numbers_alias/numbers.rs` and `jid_lookup/mod.rs` still say the Postgres impl "belongs to the wave integrator" or "comes later". The impls are now `toolaah_party::pg::*`. Those files are outside U2.00a's owned paths. | U2.00z or the doc-drift follow-up | None at runtime; docs drift only. |
| c | `add_alias` has no seam | `numbers_alias` has `add_number` + `NumberStore` but no alias core or alias store, and `PartyCore` has no `add_alias`. | M05 owner (a later CR may add an `AliasStore` seam) | `PgPartyService::add_alias` normalises with `normalize_alias`, checks and writes `party_alias` itself in `src/pg/service.rs`, in the `add_number` order: `alias/blank`, `NOT_FOUND`, `VERSION_STALE`, `alias/unique`, same-party no-op, then version bump + insert in one transaction. The rule names `alias/blank` and `alias/unique` are an assumption awaiting a written rule. |
| d | U2.00p manifest | None blocking. `sqlx` (optional), `[features] postgres = ["dep:sqlx"]` and the dev-dependencies `tokio` (workspace, `full`) and `async-trait` are present. `async-trait` is a dev-dependency only, so the boxed-future impls are written in the hand-expanded form (Requirement 3). | n/a | None. |

## Notes

- The Windows host has no Rust toolchain; `windows.log` runs the same script in WSL2 from
  PowerShell against the same `compose.test.yml` `db` profile, as `evidence/U2.00p/windows.log` does.
- Race outcomes: a unique violation on `party.code`, `party_number.wa_number` or
  `party_alias.alias_norm` maps to the same `VALIDATION` field error as the core pre-check, and a
  `party_id` foreign-key violation maps to `NOT_FOUND`. The 40001/40P01 retry loop stays with M01
  (ADR-017); here they map to `RETRY_EXHAUSTED` once.

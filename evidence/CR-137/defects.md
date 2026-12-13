# CR-137 defects: gaps left open

Ruling: Lakshmana on #811 (2026-12-13 19:02Z, per ADR-048): (1b) the impls hold a reads pool and
run their list queries outside the caller's txn, no `Tx` port change; (2) the awaiting-premium rule
as built; (3b) CR-137 is cut to `AwaitingPremium` only. CR-137 edits only its `owned_paths`
(`crates/toolaah-outbox/**`, `evidence/CR-137/**`).

| # | Gap | What is missing | Owner | Effect here |
|---|---|---|---|---|
| G1 | `PgDigestSource` is not built | `digest::DigestSource` needs `digest_queued` and `day_figures`. No doc in `04-lld/` or `contracts/` defines the source table or event, and the ref, for the eight digest sections (bookings, fixes, allocations, DOs, holds, open questions, UI edits, and the rest). Picking them is a business call (ruling 3b). Same gap as `evidence/U2.00z/defects.md` D4 and `evidence/U2.00j/defects.md` (a). | A follow-up CR once the digest sections are defined | The core-bin scheduler's `digest` job keeps its current default (`None`). |
| G2 | `PgAwaitingPremium` is not wired in | `crates/toolaah-core-bin/src/workers/scheduler.rs` `Jobs::reminders` stays `None`; building it from `PgDb::reads()` is outside CR-137's owned paths. | U2.00q (#617) | `pg::PgAwaitingPremium` exists and is tested, but no running scheduler uses it yet. `evidence/U2.00z/defects.md` D4 is closed for the impl only. |

No other gap outside the owned paths was hit.

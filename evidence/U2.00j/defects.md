# U2.00j defects: gaps found while adding the M21 Postgres stores

Base: origin/main f97975c (U2.00p #496 and U2.00a #532 merged). U2.00j edits only
`crates/toolaah-outbox/src/pg/**`, `crates/toolaah-outbox/tests/pg/**` and `evidence/U2.00j/**`.
Each gap below is logged, not fixed.

| # | Gap | What is missing | Owner | Effect here |
|---|---|---|---|---|
| a | `DigestSource` Postgres impl not built | `digest::DigestSource::day_figures` reads the FR-65 sections (bookings, fixes, allocations, DOs, holds, trades awaiting premium, open questions, UI edits) from tables of other modules, not `outbox`. | Follow-up unit (M21 + the owning modules) | No `PgDigestSource`; U2.00z keeps the digest on its current source until that unit lands. |
| b | `HandoffStore::read_row` and `load_allowlist` are not buildable on `Tx` | The `Tx` port carries only `execute` (row count) and `fetch_i64` (column 0 of row 0 as `bigint`). `read_row` needs `kind`, the destination, `claim_key` and the JID set as text; `load_allowlist` needs the `lks_jid_allowlist` JSON array. Intake forbids widening the port or running in-txn work on a second connection. | Port CR (a text or row fetch on `Tx`) before U2.00z | `PgHandoffStore::read_row` and `load_allowlist` return `INTERNAL` naming this entry and touch nothing. `Handoff::handoff` starts with `read_row`, so it cannot run on Postgres until the CR lands; `Handoff::expire_held` (only `trading_day_end`, `held_rows`, `expire`) runs today (`tests/pg/e2e.rs` `pg_expire_held_on_pg_expires_past_day_end_only`). |
| c | Plain `OutboxStore::claim` and the handoff overlap on gated rows | 0203 lets the handoff write `dest_class` on a `NEW` row; a plain claim of such a row with `gate_version` NULL would break `outbox_v4_gated_claim` and fail the whole batch. | U2.00z decides which path claims which rows | `claim` skips rows with `dest_class` set, not in (`lks_group`, `internal`), and `gate_version` NULL (`pg_claim_gated_null_version_row_is_skipped_batch_goes_on`). Such a row is never claimed by the plain worker; the handoff must take it. |
| d | The handoff txn's 1 s `lock_timeout` | 0012 and 0020 say outbox statements run with `lock_timeout = 1 s`. `PgHandoffStore` works only in the caller's `Tx` and must not `SET LOCAL` there (it would also change the later ledger statements in the same txn). | U2.00z (for example `PgDb::begin_with` with a 1 s deadline) | The store sets no timeout; a lock wait ends at whatever timeout the caller's txn has. The tests' `TestTx` sets 1 s, so `share_claim`/`read_gate` blocked by a lock return `BUSY`. |
| e | Stale seam doc comments | `queue/store.rs`, `handoff/store.rs` and `handoff/mod.rs` still say the Postgres impl "belongs to the wave integrator". The impls are now `toolaah_outbox::pg::*`. Those files are outside U2.00j's owned paths. | U2.00z or the doc-drift follow-up | None at runtime; docs drift only. |
| f | `MemHandoffStore` fails the gate read with `DEADLINE`, Postgres with `BUSY` | `MemHandoffStore::fail_gate_read` returns `DEADLINE`; a real lock wait timeout maps to `BUSY` (55P03, as `toolaah-db` maps it). | M21 owner (align the fake) | None: `Handoff` treats any `Err` from `read_gate` the same way (V13). |
| g | `complete`/`fail`/`mark_done` on `HELD_*` rows | The `OutboxStore` doc lines name only `DONE`/`DEAD` as "left as is"; `MemStore` has no held states. | M21 owner (doc line) | The Postgres store acts only on `NEW`/`CLAIMED` and leaves `HELD_GATED`/`HELD_EXPIRED` as they are (V10: held rows never take attempts and never go `DEAD`). |

## Notes

- Times: "now" is the DB `now()`; durations are bound as `bigint` microseconds
  (`now() + $n * interval '1 microsecond'`) and times as unix microseconds
  (`to_timestamp(0) + $n * interval '1 microsecond'`, read back with `extract(epoch …) * 1e6`).
  A duration past `i64` microseconds is `INTERNAL` before any statement runs.
- `allowlist_version` and `gate_version` are the setting row `ver` (ADR-024), not the seeded
  `allowlist_version` key or the `gate_version` JSON field.
- The Windows host has no Rust toolchain; `windows.log` runs the same script in WSL2 from
  PowerShell against the same `compose.test.yml` `db` profile, as `evidence/U2.00a/windows.log` does.

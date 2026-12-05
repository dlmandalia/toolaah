# CR-051 defects: gaps found while adding the M38 Postgres stores

Base: origin/main 8d98c93. CR-051 edits only `crates/toolaah-core-bin/Cargo.toml`,
`crates/toolaah-notes/{Cargo.toml,src/lib.rs,src/store.rs,tests/store.rs}`, `Cargo.lock` and
`evidence/CR-051/**`. Each gap below is logged, not fixed.

| # | Gap | What is missing | Owner | Effect here |
|---|---|---|---|---|
| a | No invoice table | `contracts/sql` has no `invoice` / `invoice_line` table, so the `NoteStore::invoice_issuer` doc SQL (`SELECT i.issuer_id FROM invoice i JOIN invoice_line l ..`) cannot run. | The unit that lands the invoice migration (M08/M38 follow-up CR) | `PgNoteStore::invoice_issuer` returns `Ok(None)` and runs no SQL, so every note takes Settings `default_issuer` (D-631). When an invoice table lands, this method needs the doc SQL. |
| b | Narrow `Tx` port | `contracts/ports` `Tx` has only `execute` (row count) and `fetch_i64` (column 0 of the first row as `bigint`). `Param` is `I64 \| Text \| Bool`. There is no row read, no text or bytea column read, no NULL bind and no array bind. | Ports CR follow-up (widen `Tx`/`Param`) | Inside the txn: NULLs are bound as a `Bool` flag plus a value (`CASE WHEN $k THEN $v END`), dates as `YYYY-MM-DD` text, timestamps as RFC 3339 text, bytea as hex `decode(.., 'hex')`, enums are read as `CASE .. END::bigint`, and `head_write` takes its events as one `jsonb_to_recordset` parameter. `note_lock` takes `note FOR UPDATE` in the txn and then reads the row and its `note_number` through the pool. `stored` reads the settlement and its ISSUED note through the pool. Both rely on the invariant in the `store.rs` module doc: the read runs before the txn writes those rows, so the committed row is the row under the lock. `trade_lock` takes 7 round trips (lock plus one per column). `claim_lock`, `series_lock` and `ask_series_lock` each take one more round trip than their doc SQL. `head_lock` takes 5 (seq plus four 8-byte hash chunks) instead of 1. |
| c | No Postgres M09 `CutStore` | U2.00b did not build a Postgres `CutStore` (`factory/jobs/261-u2-00b-m09-postgres/decision.md`). | M09 / ports CR | `TradeCutter<C>` is a generic adapter over `toolaah_trade::cut_qty::cut_qty`. It is tested with a test `CutStore` only and has no production store yet. |
| d | Q series needs an issuer, and may collide with M20 | `series.issuer_id` is NOT NULL (sql/0004), but the Q series of asks belongs to no issuer. M20's `next_q_seq` is a second source of `ask.q_no`. | M20 / M38 owners (a schema or numbering CR) | `PgSettleStore::ask_series_lock` creates the Q row once, with the lowest `issuer.id`, `fy = '-'` and `next_no = 1`, using `ON CONFLICT DO NOTHING`. With no issuer row it is `INTERNAL`. M38's `Q-nnn` and M20's q numbers can collide on the `ask.q_no` unique key; a collision would fail the ask insert with `INTERNAL`. |
| e | `round_off` is not stored | `note` has no `round_off` column. | M38 owner (a column, or a rule for `rate_basis`) | Reads recompute `round_off = amount_rupee * 100 - trunc0(qty x diff_per_kg)` at the per-kg basis (`value_at_rate(qty, diff, 1e4)`). This is exact for qty-cut notes, where `Notes::issue` gets `exact_paise` of the same product. A short-settle note made with another `rate_basis` may read back a different round-off. |
| f | U2.27 ruling superseded | `evidence/U2.27/defects.md` item 5 says "`toolaah-notes` may depend only on `toolaah-ports` and `toolaah-types`". | n/a | This CR adds `sqlx`, `serde_json` and `toolaah-trade` as optional dependencies behind the `postgres` feature, and the `lib.rs` test `notes_crate_and_0200_0201_apply` now asserts that list. The default build graph is unchanged. Item 5 is superseded by CR-051. |

## Notes

- Error codes from conflicts: `number_insert` and `settlement_insert` use `ON CONFLICT .. DO NOTHING`
  and check the row count or `RETURNING`, so 2007 / 2009 leave the caller's txn usable (no 23505
  is raised). A `fetch_i64` query never returns NULL in column 0. An unpriced trade (NULL
  `mcx_paise` or `premium_paise`) is `VALIDATION` and never 0, in both `trade_get` and `trade_lock`.
- `ask_answer`, `ask_expire` and `claim_done` set only the columns their doc SQL names
  (`ask.version` and `msg_claim.updated_at` are not bumped), as the trait docs say.
- The 40001/40P01 retry loop, `lock_timeout` and the event hash rule stay out of scope;
  `head_write` writes the hashes it is given.
- Evidence environment: the Windows host has no Rust toolchain, and during this build launching
  WSL from PowerShell failed with `Wsl/Service/E_UNEXPECTED` (host load average above 30 with
  other factory jobs). `windows.log` therefore has the PowerShell header and that failure, then
  the same evidence script run directly in the WSL2 distro (WSL2 counts as the Windows host):
  build, clippy and the no-feature run. The DB suite is in `linux.log` (same WSL2 host, same
  `compose.test.yml` `db` profile). It was not repeated for `windows.log`, because the shared test
  DB crashed into recovery twice under load during this build (a backend `exited with exit code 2`,
  followed by a 40-minute fsync recovery). Neither crash was traced to a CR-051 statement.

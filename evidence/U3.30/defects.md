# U3.30 defects (outside the owned paths; for the merger)

## D1: toolaah-settings has no PostgreSQL client for tests, so `raw_sql_dest_jid` is not written

- **Where:** `crates/toolaah-settings/Cargo.toml`. It has no `sqlx` in `[dependencies]` or
  `[dev-dependencies]` and no `postgres` feature (toolaah-docs and toolaah-outbox both have
  `sqlx = { workspace = true, optional = true }` behind `postgres = ["dep:sqlx"]`).
- **Effect:** spec requirement 7: no `Cargo.toml` edit and no other route (psql, a new crate), so
  `crates/toolaah-settings/tests/raw_sql_dest_jid/` (R14, R15, R16, R29) is left unwritten.
  Acceptance criterion 3 is not met by this pull request.
- **Fix (follow-up):** add the optional `sqlx` and a `postgres` feature to toolaah-settings, the
  same lines as toolaah-docs, then write the target in the same shape as `raw_sql_invoice`
  (`harness.rs` is copied per target).

## D2: `toolaah_app` has no privilege on `note`, so the confirm txn cannot adjust a DN (R11, R12 red)

- **Where:** `contracts/sql/0200_note.sql` creates `note` after `0014_grants_roles.sql` ran
  `grant select, insert, update on all tables in schema public to toolaah_app`, and no later file
  grants anything on `note` to the app. `0208_invoice_query_guards.sql` only revokes on it.
- **Effect:** txn §3 (confirm) takes `note FOR UPDATE` and moves ISSUED DNs to ADJUSTED as the app;
  as `toolaah_app` that UPDATE is `42501 permission denied for table note`, before T5
  (`trg_note_adjusted`) or T5b (`trg_note_adj_ref`) can run. So `r11_adjusted_without_stored_ref`
  and `r12_rewrite_dn_pointer` keep asserting the LLD behaviour (`P0001 toolaah:note_adjusted` /
  `toolaah:note_adj_ref`) and fail (spec requirement 15). Seen on PostgreSQL 16.16 with
  `contracts/sql` of origin/main `ca29305`.
- **Checked:** with `grant select, update on note to toolaah_app` added on the owner connection after
  the migrations (local run, not committed), both tests pass: T5 rejects the missing ref and the
  rewrite, T5b rejects the unlinked ref at COMMIT.
- **Fix (follow-up, contracts owner):** a new migration granting `select, update` on `note` to
  `toolaah_app` (and whatever INSERT the note writers need; DELETE stays revoked).

## Note N1: R10 UPDATE meets the grant before T4

Spec requirement 9 lists R10 UPDATE under T4 (`P0001 toolaah:adjust_append`). 0208 grants
`invoice_adjust` only SELECT and INSERT to the app, so both the UPDATE and the DELETE of an adjust
row are `42501` before T4 can fire. The test accepts T4 or `42501` for both and records that 42501
was seen. The revoke is the stronger guard and the app never updates the table (append-only), so this
is not a SQL defect and no grant should be added for it.

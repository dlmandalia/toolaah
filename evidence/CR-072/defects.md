# CR-072 defects: follow-ups for the merger (2026-12-06)

CR-072 (#618) adds `contracts/sql/0219_toolaah_app_grants.sql`: SELECT to `toolaah_app` on
`v_trade_position`, `party_contact` and `party_send_switch`, and nothing else. That resolves
`evidence/U3.31/defects.md` §1. `pending_delivery_g7_r4_readers_exclude_short_closed` and
`pending_delivery_g7_r6_pg_locks_access_share_only` now carry the default `needs PostgreSQL` ignore
reason and pass, so the G7 run needs no `--skip` (`linux.log`, `windows.log`: 17 passed, 0 failed).
`evidence/U3.31/**` is outside this CR and is left as it is; its README still shows the old `--skip`
commands.

The items below are not fixed here. Each is for a follow-up CR.

## D1: `toolaah-party` writes `party_contact` and `party_send_switch` (follow-up CR)

SELECT does not cover the `toolaah-party` stores, which run as `toolaah_app`:
- `crates/toolaah-party/src/pg/contacts.rs`: `INSERT INTO party_contact`, `UPDATE party_contact`,
  `DELETE FROM party_contact`;
- `crates/toolaah-party/src/pg/send_switch.rs`: `INSERT INTO party_send_switch`,
  `UPDATE party_send_switch`.

Those statements still fail with `42501` as `toolaah_app` until a later migration grants INSERT,
UPDATE (and DELETE on `party_contact`). The intake fixed this CR at least privilege for the read path.

## D2: `toolaah-outbox` locks `party_send_switch` FOR SHARE (follow-up CR)

`crates/toolaah-outbox/src/handoff/store.rs` reads the `party_send_switch` rows of the asked parties
`FOR SHARE`. PostgreSQL requires UPDATE (or DELETE / TRUNCATE) privilege for a row-lock clause, so
SELECT alone still gives `42501` on that path. Not granted here.

## D3: no grant to `toolaah_ro` (follow-up CR if wanted)

`evidence/U3.31/defects.md` §1 suggested granting `v_trade_position` to `toolaah_ro` too. The CR-072
scope excludes every role but `toolaah_app`, and nothing in this CR reads as `toolaah_ro`, so
`toolaah_ro` has no grant on the three relations.

## D4: other post-0014 relations not audited (follow-up CR)

0014 grants only reach relations that existed when it ran. Other relations created later may also lack
`toolaah_app` grants; this CR did not audit them. One is already visible: `note` (`0200_note.sql`)
has no `toolaah_app` UPDATE grant, so `raw_sql_invoice::adjust::r11_adjusted_without_stored_ref` and
`raw_sql_invoice::adjust::r12_rewrite_dn_pointer` fail with `42501 permission denied for table note`
where they expect `P0001`. They fail the same way on origin/main without 0219 (`baseline-main.log`),
so 0219 does not cause them; the other 20 `raw_sql_invoice` tests and every other harness that applies
`contracts/sql` pass (`linux.log`, `windows.log`). `crates/toolaah-docs/**` and any `note` grant are
outside this CR.

## Note: G7 count

The spec counted 16 database tests. The target has 15 database tests (`--list --ignored` in
`linux.log`) plus R5 and the new `pending_delivery_g7_cr072_grants_select_only`: 17, all passing.

## Note: Windows

The Windows host has no cargo (`evidence/U3.31/defects.md` §5). `windows.log` starts the same run
from Windows PowerShell 5.1 through `wsl.exe`, as U3.31 and CR-056 did.

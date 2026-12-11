# CR-081 defects: follow-ups for the merger (2026-12-07)

CR-081 (#645) adds `contracts/sql/0220_note_grants.sql`: `grant select, insert, update on note to
toolaah_app`, and nothing else. That resolves `evidence/U3.30/defects.md` D2 and the `note` part of
`evidence/CR-072/defects.md` D4. The before/after privilege diff adds exactly
`toolaah_app|note|SELECT`, `INSERT`, `UPDATE` and nothing else, for any role or relation; a second apply
leaves both dumps identical; as `toolaah_app`, DELETE and TRUNCATE on `note` are still refused with
`42501` (`linux.log`, `windows.log`). `raw_sql_invoice::adjust::r11_adjusted_without_stored_ref` and
`r12_rewrite_dn_pointer` now pass (22 passed, 0 failed); without 0220 they fail with
`42501 permission denied for table note` (`red.log`). No crate test was changed.

The items below are not fixed here. Each is for a follow-up CR.

## D1: 0218 SECURITY DEFINER can be revisited (#646, no change here)

`event_extra_short_settlement_guard()` in `0218_extra_short_settlement_q2_net.sql` is SECURITY DEFINER
because `toolaah_app` had no grant on `note`. After 0220 the app can read `note`, so #646 may decide
whether the function can run as SECURITY INVOKER. It also reads `invoice_line`; #646 must check the app's
privileges there too. Any change needs a further forward migration. Nothing in this CR touches 0218 or
the function.

## D2: the 0218 header comment is out of date (left alone)

`0218_extra_short_settlement_q2_net.sql` lines 18-21 say "toolaah_app has no grant on note (0200 ran
after 0014), and this CR changes no grant". After 0220 the first half is no longer true. 0218 is merged
SQL and stays unchanged; #646 (or whichever CR replaces the function) should state the new reason, or
drop SECURITY DEFINER.

## D3: `toolaah_app` has no privilege on `note_number` (follow-up CR)

The probes in `linux.log` and `windows.log` show `toolaah_app` has no privilege on `note_number`:
SELECT, INSERT and UPDATE all give `42501 permission denied for table note_number`. App paths that still
fail as `toolaah_app` because of it:
- `crates/toolaah-notes/src/store.rs`: `NUMBER_INSERT` (`INSERT INTO note_number`), `MAX_REV`
  (`SELECT ... FROM note_number`), `BURN` (`UPDATE note_number`), and `NOTE_LOCKED_READ`
  (`note LEFT JOIN note_number`) used by `note_lock`;
- the note issue, edit and cancel paths built on those statements, including the net-note issue
  (`crates/toolaah-notes/src/net_settle_note/`, txn2 §1 B3-B5 takes a `note_number`).

Not granted here (spec: out of scope).

## D4: `toolaah_app` has no privilege on `settlement` (follow-up CR)

`settlement` (`0200_note.sql`) has no `toolaah_app` grant either: SELECT, INSERT and SELECT ... FOR SHARE
all give `42501 permission denied for table settlement`. App paths that still fail:
- `crates/toolaah-notes/src/store.rs`: `SETTLEMENT_INSERT`, `settlement_get`, `settlement_list` and the
  settlement-by-ask read;
- `crates/toolaah-docs/src/invoice/sql.rs:61`: `SELECT id FROM settlement ... FOR SHARE` (a row lock
  needs UPDATE, or DELETE / TRUNCATE, as well as SELECT).

`settlement` is immutable (no UPDATE writer, `0200_note.sql`), so a follow-up should weigh SELECT and
INSERT against the FOR SHARE lock's need for UPDATE. Not granted here.

## Note: no `note_series` table

The spec names `note_series`. No such relation exists: CN/DN series rows live in `series` (0004; 0200
only changes its unique key and the ask kind check), which 0014's blanket grant already covers. The
probe section lists the 0200 relations found (`note_number`, `settlement`).

## Note: Windows host

PowerShell on the Windows host cannot start WSL right now (`Wsl/Service/E_UNEXPECTED`, also on #645), and
the host has no cargo or psql. `windows.log` records that, then the same `run.sh` run in WSL2 on the
Windows host against a fresh postgres:16 (WSL2 counts as the Windows host).

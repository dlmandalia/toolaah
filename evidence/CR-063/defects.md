# CR-063 defects and checks

Per `kitchen-defect-to-check`: each defect found while building this CR, and the check that now
catches it.

a. **A net `EXTRA_BILLED` event was refused by the 0212 guard.** The U2.63 builder writes `net_id`
   and no invoice keys, so 0212 raised `toolaah:fr162_extra_billed_fields` for every net event.
   Fixed by the 0218 net branch. Checks: `cr063_net_extra_billed_with_net_line_accepted`,
   `cr063_net_extra_billed_with_issued_net_extra_note_accepted` (both red against 0212 alone, see
   `red.log`), and `cr063_net_extra_billed_without_proof_rejected`.

b. **`toolaah_app` cannot read `note`.** 0014 granted the app `SELECT` on the tables of that time
   only; 0200 created `note` later and no migration grants it. A SECURITY INVOKER guard, as in
   0212, raised `42501 permission denied for table note` for the app (red step 2 in `red.log`).
   The spec rules out grant changes, so 0218 makes the guard SECURITY DEFINER with `search_path`
   pinned to the schema it is created in, `pg_temp` last (a session temp table cannot stand in for
   `note` or `invoice_line`). A trigger function cannot be called directly, so the owner's read
   reaches only this trigger. Check: `cr063_note_proof_as_toolaah_app` (runs as `toolaah_app`,
   asserts it has no `note` privilege, `prosecdef` and the pinned `proconfig`), plus the text test
   `extra_short_settlement_0218_replaces_guard_with_net_q2`.

c. **An age sweep would expire an OPEN `net_fix` ask.** The exclusion only named `carry_settle`.
   Fixed: `ASK_EXPIRY_EXCLUDE_CARRY_SETTLE` is `AND kind NOT IN ('carry_settle','net_fix')`.
   Checks: `carry_settle_ask_expiry_exclusion_const_exact` (red on the old text) and
   `cr063_age_sweep_leaves_net_fix_and_carry_settle_open` (sweep built from the constant).

## Follow-ups (outside this CR)

d. **No age-based ask sweeper exists.** Out of scope (spec). When one is written it must append
   `ASK_EXPIRY_EXCLUDE_CARRY_SETTLE`; the U2.65 m11c lint is the place to enforce that.

e. **`note` has no `toolaah_app` grant at all.** 0218 works around it for this guard only. The app's
   note paths (M38) are not checked here; whether `note` / `note_number` need an explicit grant
   migration (as 0219 did for other relations) is for the owner of those paths. The same gap makes
   `toolaah-docs` `raw_sql_invoice` `r11_adjusted_without_stored_ref` and `r12_rewrite_dn_pointer`
   fail with `permission denied for table note` on main and on this branch alike (`pg-suites.log`).

f. **Concurrent schema drops overflowed the shared lock table.** Two full `--features postgres`
   runs (the first Windows run among them) failed 10 tests at once, three of them pre-existing
   U2.62 `delivery_net_pg_*` tests, at the end of the test in `support.rs` `drop_schema`:
   `53200 out of shared memory` ("increase max_locks_per_transaction"). Root cause: each
   `DROP SCHEMA … CASCADE` locks every object of a fully migrated schema, and the nine `cr063_`
   tests took the binary from 4 to 13 concurrent drops. Fixed in the harness: `drop_schema` takes a
   session advisory lock (`toolaah_rsc_drop`) first, so drops run one at a time (the same pattern as
   `toolaah_rsc_apply`). Check: the `delivery_net` target passed 3 runs in a row and 2 concurrent
   runs with no 53200, and the Linux and Windows runs in `linux.log` / `windows.log`. A stress run
   with 3 copies of the binary at once hit `53300 too many clients` instead (connection limit of the
   shared server, not the lock table); the harness pool size is unchanged.

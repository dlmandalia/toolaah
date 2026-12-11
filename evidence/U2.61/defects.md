# U2.61 defects and merger glue

U2.61 stays inside its owned paths (issue #591 `owned_paths`: `contracts/sql/0214_delivery_net.sql`,
`0215_net_ask_event_note.sql`, `0216_trade_delivery_v_net.sql`, `0217_delivery_net_alloc_v.sql`,
`contracts/events/delivery_net.yaml`, `evidence/U2.61/**`). The items below need files this unit does
not own. None of them turns `factory/checks.sh` red.

## Glue for the U2.56 owner or the merger

1. **`evidence/U2.56/sql/run.sh` breaks at 0215.** Its prelude (`evidence/U2.56/sql/00_prelude.sql`)
   runs after the migrations below 0210 and creates a stand-in `invoice_line(id, trade_id, rate_paise,
   invoice_id)` when the table is absent. 0215 now creates the real table with a plain `CREATE TABLE`
   (ruling-0720: a stand-in is never adopted silently), so the script stops there. Captured run
   (full output in `evidence/U2.61/u256-run.log`):

   ```
   psql:/tmp/u256-evidence/checks/00_prelude.sql:42: NOTICE:  stand-in: minimal invoice_line(id, trade_id, rate_paise, invoice_id) (U2.52 not on main)
   ...
   apply 0215_net_ask_event_note.sql
     psql:/tmp/u256-evidence/sql/0215_net_ask_event_note.sql:98: ERROR:  relation "invoice_line" already exists
   ```

   Fix (U2.56 owner): drop the `invoice_line` stand-in from the prelude, and rewrite the
   `INSERT INTO invoice_line (id, trade_id, rate_paise, invoice_id)` fixture in `a_guards.sql` for the
   real table: `id` is `GENERATED ALWAYS` (read it back with `RETURNING id`), and `invoice_id` must name an
   existing `invoice` row (FK). The script is historical
   evidence; `factory/checks.sh` does not run it. Not edited here (`evidence/U2.56/**` is not owned). The
   scratch database it left behind on the shared `db` container was dropped after the capture.

## Out of this unit's paths (follow-ups)

2. **Startup refusal for a superuser / BYPASSRLS `toolaah_app` (guards §1, M6).** The SQL side is proven
   (check f: `SELECT rolsuper OR rolbypassrls FROM pg_roles WHERE rolname='toolaah_app'` is false). The
   Rust refusal to start when it is true belongs in core-bin startup, which is not in this unit.
3. **Stale LLD heading.** `04-lld/12-delta-v061-data.md` (product and kitchen copies) still heads 0215
   "(ALTER-only on existing tables)". Ruling-0720 makes 0215 create `invoice_line`; the bullet text is
   already updated, the heading is not. Docs are outside `owned_paths`.
4. **EXTRA_BILLED stays closed.** `crates/toolaah-delivery/src/pg/extra_short_store.rs`
   (`EXTRA_BILLING_CLOSED`, "extra-weight billing is off until invoice_line lands (U2.61)") keeps the
   per-trade EXTRA_BILLED leg off. Now that `invoice_line` exists, a follow-up must re-open it (and its
   test `crates/toolaah-delivery/tests/pg/extra_short.rs`).

## Found while building (for the owners named)

5. **`toolaah_app` has no grant on `note`.** `note` (0200) was created after the one-off
   `grant ... on all tables` of 0014, and no later file grants it (0208 only revokes). The ISSUED net note
   (U2.64 `net_settle_note`) and every other app INSERT into `note` will get 42501. The evidence inserts
   notes as the owner role (checks c and d, labelled "owner"). Owner: CR-064 / U2.64 or a grants CR like
   CR-072.
6. **Net `EXTRA_BILLED` events and the 0212 guard.** The 0212 insert guard requires `invoice_id` and
   `invoice_line_id` on every EXTRA_BILLED event; the net event's `after` (api §6) carries `net_id` and no
   line id. Net EXTRA_BILLED events stay rejected until CR-063 lands `0218_extra_short_settlement_q2_net.sql`
   (q2 = net line or ISSUED NET_EXTRA note). Out of scope here (spec "Out of scope").
7. **Rule names for the M18 error map (api §2).** api §2 maps `toolaah:net_immut`, `toolaah:net_sums` and
   `toolaah:invoice_issued`. This unit raises `toolaah:net_immut` from every net guard (insert, member,
   trade key, credit status and cap, transition, child immutability), `toolaah:net_sums` from
   `trg_dn_sums`, `toolaah:invoice_issued` from the three invoice-line / issued-invoice guards, and
   `toolaah:ask_answer_once` from `trg_ask_answer_once`, which api §2 does not list yet. The U2.63 error map
   needs a row for it (2030 "answered ask" fits the api §1 wording).
8. **0215 backfill needs `SET CONSTRAINTS ... IMMEDIATE`.** On a database with a superseded chain, the
   backfill `UPDATE invoice` queues the deferred v048 checks `trg_inv_current_parent` / `trg_inv_no_cycle`
   (rows with `supersedes_id`), and `ALTER TABLE invoice ENABLE TRIGGER` then fails with "cannot ALTER
   TABLE "invoice" because it has pending trigger events". 0215 runs those two checks immediately after
   the backfill (they pass on consistent data) and only then re-enables T1. Found by the seed's superseded
   chain in `evidence/U2.61/sql/00_seed.sql`; the same applies to any future data fix on `invoice`
   inside a migration (the 0213 pattern on `trade` has no deferred trigger, so 0213 is unaffected).

## Cargo suites (spec Req 11): red on main too, not caused by this unit

10. **`toolaah-docs` `raw_sql_invoice` r11/r12 fail with 42501 "permission denied for table note".**
    `adjust::r11_adjusted_without_stored_ref` and `adjust::r12_rewrite_dn_pointer` expect P0001 but
    `toolaah_app` cannot write `note` (item 5). They fail the same way on `origin/main` without U2.61
    (`evidence/U2.61/baseline-main.log`, base f6644f3; the later 0219 grants touch only
    `v_trade_position`, `party_contact` and `party_send_switch`). Fixing it needs a `note` grant in a new
    migration and is outside `owned_paths`; the tests are not edited. Every other pg suite is green.
11. **`toolaah-core-bin` `workers::holding_lock_order_n1` flaked once** in the Linux run ("canceling
    statement due to lock timeout"; outbox/`msg_claim`, no `delivery_net` table involved) on the shared
    `toolaah_test` database while other jobs were running. Rerun with the same env: 3/3 pass alone, and
    the whole `workers` suite passes 17/17 (tail of `evidence/U2.61/linux.log`).

## Columns named, not added (ruling-0720 "name it in the PR")

9. `invoice_line` has exactly the ruling's 7 columns. A billed quantity (`qty_e4`) and tax split are not
   on the line; today the 0212 q2 read and `INVOICE_LINE_INSERT` need neither. If the invoice render or
   GST return needs per-line weight or tax, that is a separate CR.

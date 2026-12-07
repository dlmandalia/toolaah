# CR-062 notes

CR-062 adds the `netted` term and the net short rows to the FR-157 pending-delivery report
(`04-lld/12-delta-v061-api.md` §7). It changes no migration and no view.

## Q-1..Q-4 real-name check
Checked against `contracts/sql/` on `origin/main` (U2.61 merged: 0214-0217) before any code was written.

| Q | LLD name | Real name on main | Used by CR-062 |
|---|---|---|---|
| Q-1 | invoice "ISSUED" | `invoice.issued_at IS NOT NULL` (0215) | no |
| Q-2 | `allocation.do_id` | `allocation.do_id` (0215) | only by the pg test seed (`trg_dnt_member` needs it), not by the report |
| Q-3 | `invoice_line.invoice_id` | `invoice_line.invoice_id` (0215) | no |
| Q-4 | `note.net_kind` vs `note.kind` | `note.net_kind`, its own column; `note.kind` stays CN/DN (0215) | no |

The report statement reads only these net names, all as they exist on main:

| Name | Defined in |
|---|---|
| `delivery_net.status` (`AWAIT_PICK`, `CARRIED`, `PRICE_DIFF_AWAIT_FIX` = live, as `ix_dn_live`) | 0214 |
| `delivery_net_trade.trade_id` (and `net_id` for the join to `delivery_net.id`) | 0214 |
| `delivery_net_alloc_v.alloc_e4` (grouped by its `trade_id`) | 0217 |
| `trade_delivery_v.pending` | 0216 |

No name was added or renamed, and there is no semantic change to any of them.

## Live tests
`crates/toolaah-read/tests/pg/` now applies every `contracts/sql/*.sql` in file-name order, so
`TOOLAAH_TEST_DB_URL` must name the migration owner role (the `compose.test.yml` `db` superuser,
password from `tests/.secrets/pg_super_password` in `PGPASSWORD`). Without the URL each test prints
`SKIP pg` and passes; `linux.log` and `windows.log` show they ran with no `SKIP pg` line.

## Not covered here
- The 5-year bench, p95/p99 timing and the `pg_locks` bench for G-61-1 (U3.32). The plan-shape test
  in `tests/pg/net.rs` runs on the small golden seed.
- A void or closed-short member inside a live net is not guarded (spec Assumptions); such a member
  could make a line's `netted` negative. 0214's M6 guards keep members frozen, and any guard belongs
  to U2.61's data model.

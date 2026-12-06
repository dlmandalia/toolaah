# U3.32 defects (outside the owned paths; for the merger)

Two tests stay red against the merged schema. Each asserts the LLD behaviour; neither is weakened,
skipped or marked `should_panic` (spec requirement 9). Seen on PostgreSQL 16.16 with `contracts/sql`
of origin/main 2dd3019 (linux.log, windows.log).

## D1: `toolaah_app` has no privilege on `note`, so no net note can be written (G-61-4 red)

- **Test:** `delivery_net_g7::immut::g61_4_second_issued_note_per_net`.
- **Where:** `contracts/sql/0200_note.sql` creates `note` after `0014_grants_roles.sql` ran its one-off
  `grant select, insert, update on all tables in schema public to toolaah_app`. No later file grants
  anything on `note` to the app (0208 only revokes; 0215 adds `net_id`, `linked_inv_no`, `net_kind`
  and `ux_note_net_issued` but no grant).
- **Effect:** the second ISSUED note of a net, as `toolaah_app`, is `42501 permission denied for
  table note`, not `23505 ux_note_net_issued`. The guard is never reached, and the allowed direction
  of guards §2 ("one ISSUED note per net") cannot run as the app either: the U2.64 net note writer
  gets 42501 on its first INSERT. Same root as U3.30 defects D2 and U2.61 defects item 5.
- **LLD:** `12-delta-v061-guards.md` §2 rows "second ISSUED note per net | `ux_note_net_issued`" and
  "Allowed direction: one ISSUED note per net"; `12-delta-v061-g7.md` G-61-4.
- **Fix (contracts owner):** a new migration granting `select, insert, update` on `note` to
  `toolaah_app` (DELETE and TRUNCATE stay revoked).

## D2: no database guard rejects an over-stamp (G-61-12 red)

- **Test:** `delivery_net_g7::credit::g61_12_over_stamp_breaks_identity`.
- **Where:** the settle stamp columns `trade.closed_short_at` / `short_closed_qty` (0209). Their only
  guard, `trg_trade_closed_short_immut`, allows NULL -> value once with any quantity; the CHECK
  `trade_closed_short_pair_ck` only pairs the two columns. Nothing in 0214-0218 ties a member's stamp
  to `resid_e4 - SUM(credit_e4)` or to `qty - delivered_qty`.
- **Effect:** on the G-61-12 net (T2 qty 5, 4.8 delivered after a 0.1 credit, resid 0.3), the CR-034
  stamp statement with `short_closed_qty` 0.3 instead of 0.2 commits as `toolaah_app`. T2 then reads
  `delivered 4.8 + pending 0 + short_closed 0.3 = 5.1 <> qty 5.0`. The positive control on party A
  (stamp 0.2) commits and the identity holds.
- **LLD:** `12-delta-v061-g7.md` G-61-12 ("over-stamp raw SQL fails the identity"). guards §1 / §2 have
  no row for it, so the LLD names no guard; the test asserts the identity and that T2 stays unstamped.
- **Fix (contracts owner, with the LLD author):** a guard on the stamp of a net member, e.g. a BEFORE
  UPDATE trigger on `trade` rejecting `delivered_qty + short_closed_qty > qty` (FR-17), or a ruling
  that the identity is an application invariant only (then G-61-12's raw part moves to e2e).

# U2.46 defects: CR-030 follow-ups outside this unit's paths

Spec: `factory/jobs/202-u2-46-w2-integrator/spec.md` (issue #366). U2.46 owns only
`contracts/sql/0204_booking_post.sql`, `contracts/sql/0205_booking_post_guards.sql`,
`contracts/events/booking_post.yaml`, `contracts/openapi/paths/booking_post.yaml`, the three takeovers
(`contracts/sql/lock_order.txt`, `crates/toolaah-core-bin/Cargo.toml` `[features]`,
`toolaah-wa-bridge/package.json` `scripts.build:prod`) and `evidence/U2.46/**`, plus the ruling's
narrow exception below. Each entry is for the merger or the named owner.

## Ruling exception (Lakshmana for Dipen, 05-12 05:40 IST, option A)

The 18-line `lock_order.txt` broke three workspace tests that pin the old list. Under the ruling, U2.46
edited these four files only to insert `booking_post` at line 2 and keep each array in step with the
18-line contract, with no other logic change:

- `crates/toolaah-db/src/db/lock_order.rs`: `LOCK_ORDER` 13 -> 18 (`booking_post`, and `settlement`,
  `note`, `note_number`, `party` so it still equals the file, as its unit test asserts).
- `crates/toolaah-outbox/tests/handoff/lint.rs`: `F8` 17 -> 18 (`booking_post`).
- `crates/toolaah-notes/src/settle.rs`: `LOCK_ORDER` 17 -> 18 (`booking_post`).
- `crates/toolaah-notes/tests/lock_order.rs`: `LOCK_ORDER.len()` 17 -> 18.

The issue's `owned_paths` and spec Requirement 1 ("all `src/**` byte-identical") do not list them; an
ownership check run from the issue meta will flag them. That is expected under the ruling.

## Follow-ups

| # | Gap | Why not here | Owner |
|---|---|---|---|
| a | `contracts/openapi/core-v1.yaml` has no `$ref` for the nine new paths (`/wa/outbox/{id}/fail`, `/wa/outbox/{id}/unknown`, `/booking-posts/held`, `/booking-posts/{id}/resend`, `/booking-posts/{id}/mark-sent`, `/booking-posts/{id}/drop`, `/booking-posts/{id}/events`, `/booking-posts/alerts`, `/booking-posts/digest`) and `Problem.code` does not list `BOOKING_POST_STATE`, `BULLION_JID_PINNED`, `CLERK_SEEN_REQUIRED`, `BOOKING_GUARD_TRIPPED`, `FAIL_NOT_PRESEND` (2014-2018). | `core-v1.yaml` is U0.1's, read-only here. | Merger / M00 CR batch |
| b | `contracts/errors.toml` has no 2014-2018 (source: `04-lld/00-error-codes-2.md`). | U0.1's file. | Merger / M00 CR batch |
| c | `/wa/outbox/{id}/ack` in `contracts/openapi/paths/wa.yaml` still returns a bare 200 and its body has no `lease_token`. api §1 wants body `lease_token?` and 200 `{booking_post_id, state, posted}`. | `paths/wa.yaml` is read-only here. | Merger / U2.47-U2.49 |
| d | 2015 `BULLION_JID_PINNED` is not on the settings allowlist route (`contracts/openapi/paths/settings.yaml` / `outbound.yaml`). 0205's T6 raises `toolaah:bullion_pin`, which the app maps to 2015. | Settings paths are not owned here. | Merger / U2.41 |
| e | `evidence/U0.13/check_sql.sh` (and `evidence/U0.5/check_sql.sh`) pin the old 13-line `lock_order.txt`, so their `lock_order_txt_*` check now fails against this tree. | U0.13 / U0.5 evidence, not owned. | Merger (update or retire the pinned list) |
| f | 0204 drops and re-creates the outbox state and kind CHECKs as `outbox_state_check` (`NEW, CLAIMED, DONE, DEAD, HELD_GATED, HELD_EXPIRED, UNKNOWN, FAILED_PRESEND, RETIRED`) and `outbox_kind_check` (0012's ten kinds plus `booking_post`). Any later migration that widens either must start from these sets, or it drops values. | Design note for later migrations. | Every later outbox-widening migration |
| g | `toolaah_ops` has `select, delete` on `outbox` but no `select` on `booking_post`. T7 (`trg_outbox_bp_no_del`) is security invoker and reads the parent, so an ops prune of a `booking_post` outbox row fails with 42501 instead of applying the T7 predicate. Generic outbox prunes are not affected (the trigger's WHEN is `kind = 'booking_post'`). | The spec's grant list (data §4) has no ops grant; adding one is outside it. | M00 CR (grant `select on booking_post to toolaah_ops`) |
| h | `booking_post.ack_outbox_id` references `outbox(id)` with no `on delete` action, so the outbox row a device ack points at can never be pruned while the `booking_post` row exists (and `booking_post` is never deleted, T7). | LLD data §1 DDL as written. | LLD owner (data §1) |

## Spec drift (noted for a re-issued spec, not blockers)

- `contracts/events/` already had `note.yaml` and `outbound.yaml` (top-level `events:` list of
  `action` / `object_type` / `payload`) when this unit was built. The spec's "first file in
  `contracts/events/`" assumption is stale. `booking_post.yaml` follows the spec's `sse` + `audit`
  shape; a re-issued spec should decide whether to align it with the existing files.
- `0203_outbox_gate.sql`, `0209`, `0211` and `0214` are on main. The spec's check order "merged
  files, then 0204 and 0205" would apply 0209+ before 0204. `check_sql.sh` applies every
  `contracts/sql/0*.sql` in real numeric order instead (0204 and 0205 between 0203 and 0209), which
  is the deploy order, and times only 0204+0205. A second check applies 0204+0205 on a database
  without 0203.
- The 503 responses are inline (`x-error-codes: [3001, 3004, 3006]`, as in `paths/wa.yaml`), since one
  status key cannot `$ref` three core responses. Likewise each 409 lists 2014 and 2001 inline.

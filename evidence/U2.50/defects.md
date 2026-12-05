# U2.50 defects: CR-032 follow-ups outside this unit's paths

Spec: `factory/jobs/226-u2-50-w2-integrator/spec.md` (issue #395). U2.50 owns only
`contracts/sql/0206_invoice.sql`, `0207_dest_jid_banner.sql`, `0208_invoice_query_guards.sql`,
`contracts/events/invoice.yaml`, `contracts/events/query_escalate.yaml`,
`contracts/openapi/paths/invoice.yaml`, `contracts/openapi/paths/query_escalate.yaml`, the takeover of
`contracts/sql/lock_order.txt` and `evidence/U2.50/**`. Each entry is for the merger or the named owner.

## Resolved by ruling: workspace tests pinned the 18-line `lock_order.txt`

The 22-line `lock_order.txt` (Requirement 20) made `cargo test --workspace` fail in four tests, all in
files this unit does not own (U2.46 hit the same and got a ruling exception, `evidence/U2.46/defects.md`):

| Test | File that pins the old list |
|---|---|
| `toolaah-db` `db::lock_order::tests::lock_order_matches_contract_file` | `crates/toolaah-db/src/db/lock_order.rs` (`LOCK_ORDER: [&str; 18]` must equal the file) |
| `toolaah-notes` `canonical_list_keeps_w0_order` | `crates/toolaah-notes/tests/lock_order.rs` (`LOCK_ORDER.len() == 18`), `crates/toolaah-notes/src/settle.rs` (`LOCK_ORDER` lacks `invoice`, `invoice_bind_prompt`, `invoice_adjust`, `banner`) |
| `toolaah-outbox` `lock_order::f8_matches_lock_order_txt` (handoff) | `crates/toolaah-outbox/tests/handoff/lint.rs` (`F8` lacks the four new names) |
| `toolaah-outbox` `booking_post_lock_order_txt_is_read_from_contracts` | `crates/toolaah-outbox/tests/booking_post/lint_lock_order.rs` (`order.len() == 18`) |

Ruling (Lakshmana, decider for Dipen) 05-12 19:50 IST: option A, the same exception as U2.46. U2.50 may
edit exactly these five files, only to insert `invoice`, `invoice_bind_prompt`, `invoice_adjust` and
`banner` at their `lock_order.txt` positions and bump 18 to 22. This amends spec AC 1 for these five files
only. Done in one commit with no other logic or test change; `factory/checks.sh` passes (`linux.log`).

## Follow-ups

| # | Gap | Why not here | Owner |
|---|---|---|---|
| a | `contracts/errors.toml` has no 2019-2025 (`INVOICE_STATE`, `INVOICE_CHECK`, `QUERY_ESCALATE_STATE`, `DEST_JID_PINNED`, `BIND_TOKEN_STALE`, `INVOICE_QUERY_GUARD_TRIPPED`, `MSG_CLAIM_REQUIRED`; source `04-lld/00-error-codes-2.md`), and `core-v1.yaml` `Problem.code` does not list those names. | U0.1's files. | Merger / M00 CR batch |
| b | `contracts/openapi/core-v1.yaml` has no `$ref` for the eight new paths (`/invoices`, `/invoices/{id}/current`, `/invoices/{id}/bind-prompt`, `/invoices/confirm`, `/wa/invoices/confirm`, `/asks/{id}/escalate`, `/banners`, `/dest-jid/{jid}`), so codegen does not see them yet. | `core-v1.yaml` is read-only here. | Merger |
| c | `/wa/outbox/{id}/ack`, `/fail` and `/unknown` (in `paths/wa.yaml` and `paths/booking_post.yaml`) do not document kind `query_escalate`: ack returns `{ask_id, state:'DONE'}` and a late ack after UNKNOWN does not send; `/fail` reuses 2018 and max 3 auto retries then HELD; `/unknown` is terminal UNKNOWN; stale attempt is 2014 / NFR-17 200 (api §1). | Existing paths files are not this unit's. | U2.51 / merger |
| d | The lock-order lint must map `dest_jid` to the `setting` slot (txn F8 note); `dest_jid` is deliberately not in `lock_order.txt`. | Lint is U2.52 / U3.30. | U2.52, U3.30 |
| e | `evidence/U0.5/check_sql.sh`, `evidence/U0.13/check_sql.sh` and `evidence/U2.46/check_sql.sh` pin older `lock_order.txt` lists (13 and 18 lines) and now print FAIL for their lock-order check. | Other units' evidence. | Merger (accept as historical, or re-pin) |
| f | api §1 says `PUT /v1/dest-jid/{jid}` with an empty class deletes the row (200), but data §4 gives `toolaah_app` no DELETE on `dest_jid` (and 0208 revokes it). `putDestJid` here takes only `lks_group` / `dipen_admin`. | Conflict between two LLD files; the threat model (data §4) was followed. | U2.51 (LLD follow-up) |
| g | txn §4 and api §1 mention `auto_attempts <= 3` on the query_escalate outbox row; data §1 defines no such column, so none was added. | Not in data §1-§2 (spec Out of scope). | U2.51 (LLD follow-up) |
| h | The 0203 V4 CHECK `outbox_v4_gated_claim` is recreated in 0207 with `kind = 'query_escalate' or ...`: a CLAIMED `dipen_admin` row of that kind is covered by `outbox_qe_claimed_check` (`allowlist_version` + `claim_until`), not `gate_version` (api §1, M3). Unchanged for every other kind. | A technical contract call made by the spec; the LLD does not mention V4. | LLD follow-up (Nila) |
| i | T5 (`trg_note_adjusted`) keeps the merged G11 edge ISSUED -> SUPERSEDED (notes edit and cancel, `crates/toolaah-notes/src/store.rs` `NOTE_SUPERSEDE`). It rejects only moves into ADJUSTED from anything but ISSUED, any move out of ADJUSTED, ADJUSTED with a null ref, a ref rewrite, and a ref to a missing invoice. Read literally, data §2 "ISSUED->ADJUSTED only" would break the merged notes edit/cancel txns. | Merged behaviour kept (spec Requirement 2 spirit). | LLD follow-up (Nila) |
| j | spec acceptance 11 greps `resend` case-insensitively over `contracts/events/query_escalate.yaml`; the required action `query_escalate.failed_presend` (and `gowa_presend_class`) contain the substring `presend`, so that grep cannot return nothing. `check_openapi.py` matches `resend` at a word start instead. | The required action name is fixed by the spec. | Spec / reviewer note |

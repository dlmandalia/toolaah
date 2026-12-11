# U3.30 coverage of the table §4 broken variants

Where each broken variant of `04-lld/09-delta-v048-table.md` §4 fails in this pull request. Model
tests are in `ops/model-check-invoice/tests/variants.rs` and `ops/model-check-query/tests/variants.rs`
(each asserts the checker finds a counterexample for the named property). Raw-SQL tests are in
`crates/toolaah-docs/tests/raw_sql_invoice/` and `crates/toolaah-outbox/tests/raw_sql_query_escalate/`
and run as `toolaah_app`.

| # | Table §4 variant | Fails in |
|---|---|---|
| 1 | generic lease expiry re-queues `query_escalate` to NEW | model `broken_generic_lease_expiry_requeues_to_new_fails` (NEVER_NEW_DEAD); raw-SQL `r17_back_to_new` |
| 2 | two concurrent first-CURRENT on the same live key leave two CURRENT (or two roots) | model `broken_two_first_current_same_live_key_fails` (ONE_CURRENT); raw-SQL `r03_two_current_same_party_booking`, `r04_two_current_same_party_do`, `r05_two_current_same_chain_root`; ×100: follow-up: races |
| 3 | two concurrent confirms same old / same new leave two CURRENT or two adjusts | model `broken_two_concurrent_confirms_fails` (ONE_CURRENT or ONE_ADJUST); raw-SQL `r09_second_adjust_same_pair`; ×100: follow-up: races |
| 4 | new-CURRENT-first leaving two CURRENT | model `broken_new_current_first_fails` (ONE_CURRENT) |
| 5 | `is_current` vs status drift | model `broken_is_current_status_drift_fails` (DRIFT); raw-SQL `r06_is_current_status_drift` |
| 6 | dest_jid same JID in two classes | not covered: R14 lives in `raw_sql_dest_jid`, not written (defects.md D1); follow-up |
| 7 | CAS then lock the other invoice | follow-up: races / lock tests |
| 8 | retry worker locks outbox before ask | follow-up: races / lock tests |
| 9 | dup adjust two rows | model `broken_duplicate_adjust_fails` (ONE_ADJUST); raw-SQL `r09_second_adjust_same_pair` |
| 10 | DN `adjusted_in_invoice_id` rewritten on a second supersede | model `broken_dn_pointer_rewritten_on_second_supersede_fails` (DN_POINTER); raw-SQL `r12_rewrite_dn_pointer` (red: defects.md D2) |
| 11 | banner rolled back / missing on 3006 retry | model `broken_banner_missing_on_3006_retry_fails` (BANNER); raw-SQL `r26_escalate_without_banner_fails_at_commit` |
| 12 | raw-SQL `query_escalate` COMMIT with no banner (M1, R26) | raw-SQL `r26_escalate_without_banner_fails_at_commit` |
| 13 | handoff fail leaves NEW (M2) | model `broken_failed_handoff_leaves_new_fails` (HANDOFF) |
| 14 | lease starts at enqueue / UNKNOWN with no send (M3) | model `broken_lease_starts_at_enqueue_fails` (STAMP_AT_CLAIM); raw-SQL `r19_claimed_without_stamps` (the CLAIMED stamps CHECK) |
| 15 | `/fail` with an unseeded class succeeds / auto-retries (M4) | model `broken_fail_with_unseeded_class_auto_retries_fails` (SEEDED_RETRY) |
| 16 | raw-SQL write to `gowa_presend_class` (R27) | raw-SQL `r27_write_gowa_presend_class`, `r23_insert_migration_owned_catalog` |
| 17 | WA confirm without `msg_claim` | follow-up: races / lock tests |
| 18 | auto-bind from FR-156 prompt | model `broken_auto_bind_from_fr156_prompt_fails` (FR155) |
| 19 | auto-escalate | model `broken_auto_escalate_fails` (TAPPED) |
| 20 | rewrite of posted ledger / sheet / settlement / DN amount | model `broken_posted_amount_rewritten_fails` (POSTED); raw-SQL `r10_update_or_delete_adjust` (adjust append-only) |
| 21 | empty allowlist retried to DEAD | model `broken_empty_allowlist_retried_to_dead_fails` (NEVER_NEW_DEAD); raw-SQL `r17_to_dead` |
| 22 | direct GOWA bypass | model `broken_direct_gowa_bypass_fails` (VIA_CLAIM) |
| 23 | unlinked outbox id posts / auto-sends | model `broken_unlinked_outbox_id_auto_sends_fails` (VIA_CLAIM) |
| 24 | confirm names a different pair than the bind token and still binds | model `broken_confirm_names_other_pair_than_token_fails` (TOKEN) |
| 25 | second escalate key on the same `ask_id` | model `broken_second_escalate_key_same_ask_fails` (ONE_ESCALATE); raw-SQL `r18_two_live_rows_same_ask` |
| 26 | clerk resend from HELD/UNKNOWN | model `broken_clerk_resend_from_held_or_unknown_fails` (NO_RESEND) |
| 27 | raw-SQL CURRENT with neither key or null `party_id` (CHECK, not an app 409) | raw-SQL `r01_current_without_booking_or_do`, `r02_current_with_null_party` |
| 28 | two neither-key CURRENT (R3-1 race) | model `broken_two_neither_key_first_current_fails` (KEYS); raw-SQL `r01_current_without_booking_or_do`; ×100: follow-up: races |

## Not covered by this pull request

G7 conditions 3 (bind-race ×100), 6 (lock tests and the lock-order / no-net-I/O lint) and 7 (the
benches `bench_supersede_txn`, `bench_escalate_txn`, `bench_first_current`,
`bench_burst20_invoice_query`) are **not** covered by this pull request. They go to follow-up issues
in the same owned paths (`invoice_races/**`, `query_escalate_races/**`, `ops/bench/invoice_query/**`).
Also not covered: the `raw_sql_dest_jid` target (R14-R16, R29; defects.md D1).

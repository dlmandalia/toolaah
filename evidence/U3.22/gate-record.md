# U3.22 gate record (FR-124..128)

This file is a record only (ADR-046: renamed from `hidden-gate.md`). `toolaah-holdout` was not read or cloned.

## 1. PR head: no `hidden-gate` check ran

No `hidden-gate` check ran on PR #771. Head commit when checked: `999406eb7f567728f3c5d606f28765c1d14ee433` (12-12-2026).

- `.github/workflows/` on this branch has `ci-win-selfhosted.yml`, `ci.yml`, `factory-checks.yml` and `ui-fidelity.yml`. None of them is a `hidden-gate` workflow.
- GitHub Actions is billing-blocked and is not the merge bar (ADR-023/037). Every check GitHub queued failed in about 2s without starting: "The job was not started because recent account payments have failed or your spending limit needs to be increased."

`gh pr checks 771`:

```text
factory-checks	fail	2s	https://github.com/dlmandalia/toolaah/actions/runs/48850122338/job/150212987087
rust (ubuntu-latest)	fail	2s	https://github.com/dlmandalia/toolaah/actions/runs/48850122261/job/150212987097
rust (windows-latest)	fail	2s	https://github.com/dlmandalia/toolaah/actions/runs/48850122261/job/150212987080
rust-pg (ubuntu-latest, postgres:16)	fail	2s	https://github.com/dlmandalia/toolaah/actions/runs/48850122261/job/150212986704
rust-pg-all (ubuntu-latest, postgres:16)	fail	2s	https://github.com/dlmandalia/toolaah/actions/runs/48850122261/job/150212987287
ui-fidelity	fail	2s	https://github.com/dlmandalia/toolaah/actions/runs/48850122476/job/150212987586
```

## 2. Operator's local run on the base commit

Source: `/home/dipen/hidden-gate-out/main-e58e591a.txt`, run by the operator on origin/main `e58e591a` at 12-12-2026 02:14 IST (`run-main-e58e591a.txt`: `exit=1`).

**This run is on the base commit, before this PR's tests exist.** Its results do not describe the PR head. The feedback quoted 0 PASS / 40 FAIL. The grep below finds 147 lines that carry FR-124..FR-128: 0 PASS and 147 FAIL.

Counts:

```text
hidden-gate: N/A no holdout tests for main-e58e591a
hidden-gate: source=local-dir
hidden-gate: junit=/tmp/hidden-gate-junit-41p_mvqc
hidden-gate: FAIL (2648 failed of 2678)
lines with FR-12[4-8]: 147 (PASS 0, FAIL 147)
all result lines: PASS 30, FAIL 2648
```

Lines that carry FR-124..FR-128 (`grep 'FR-12[4-8]'`), copied as they are:

```text
hidden-gate: test_gc16_35455_receivable_any_split / ['FR-126', 'AT-FR-126-a', 'GC-16', 'spec:ac-1'] / FAIL
hidden-gate: test_each_side_own_mcx_plus_premium / ['FR-126', 'AT-FR-126-f', 'spec:req-2', 'spec:req-3'] / FAIL
hidden-gate: test_fr45_half_away_from_zero_positive / ['FR-45', 'AT-FR-127-e', 'spec:ac-3', 'spec:req-6'] / FAIL
hidden-gate: test_fr45_half_away_from_zero_negative / ['FR-45', 'AT-FR-127-f', 'notes:s3-cn-50', 'spec:ac-4', 'spec:ac-7'] / FAIL
hidden-gate: test_single_rounding_sub_paise_kept / ['FR-45', 'AT-FR-127-e', 'spec:req-3', 'spec:ac-3'] / FAIL
hidden-gate: test_zero_diff_and_zero_rupee_no_note / ['FR-126', 'notes:s3-zero-diff', 'spec:req-5', 'spec:ac-6', 'spec:assumption-4'] / FAIL
hidden-gate: test_reference_sweep_exact_round_off_direction / ['FR-126', 'FR-45', 'AT-FR-126-f', 'spec:req-3', 'spec:req-6', 'spec:ac-2'] / FAIL
hidden-gate: test_builder_tests_named_documented_green / ['AT-FR-126-a', 'AT-FR-126-f', 'AT-FR-127-e', 'AT-FR-127-f', 'AT-FR-129-a', 'GC-16', 'spec:req-10', 'spec:ac-1', 'spec:ac-2', 'spec:ac-3', 'spec:ac-4', 'spec:ac-5'] / FAIL
hidden-gate: test_fy_label_rollover_31_mar_1_apr / ['FR-127', 'AT-FR-127-d', 'spec:R4', 'spec:AC4-iii'] / FAIL
hidden-gate: test_fy_label_two_digit_padding_and_century / ['FR-127', 'spec:R4', 'spec:assumption-fy-label'] / FAIL
hidden-gate: test_mutant_fy_rule_killed_by_at_fr_127_d / ['FR-127', 'AT-FR-127-d', 'spec:R4', 'spec:R8', 'spec:AC4-iii'] / FAIL
hidden-gate: test_mutant_round_half_down_killed_by_at_fr_127_e / ['FR-45', 'AT-FR-127-e', 'spec:R6', 'spec:AC5'] / FAIL
hidden-gate: test_mutant_round_sign_naive_killed_by_at_fr_127_f / ['FR-45', 'AT-FR-127-f', 'spec:R6', 'spec:AC6'] / FAIL
hidden-gate: test_mutant_settings_keys_killed / ['FR-127', 'FR-47', 'AT-FR-127-d', 'spec:R3', 'spec:R9', 'spec:R10', 'spec:AC4-ii', 'spec:AC4-vi', 'spec:AC11'] / FAIL
hidden-gate: test_mutant_rn_suffix_killed_by_edit / ['FR-127', 'spec:R10', 'spec:R11', 'spec:AC7'] / FAIL
hidden-gate: test_builder_at_filters_each_run_and_pass / ['AT-FR-127-a', 'AT-FR-127-b', 'AT-FR-127-c', 'AT-FR-127-d', 'AT-FR-127-e', 'AT-FR-127-f', 'AT-FR-129-a', 'spec:R16', 'spec:AC1-AC11'] / FAIL
hidden-gate: test_source_bans_float_tax_clock_draft_other_kinds / ['FR-129', 'FR-127', 'FR-45', 'spec:R4', 'spec:R6', 'spec:R7', 'spec:R8', 'spec:R13', 'spec:AC12'] / FAIL
hidden-gate: test_source_store_trait_issuer_lines_port / ['FR-127', 'FR-129', 'spec:R2', 'spec:R3', 'spec:R13', 'spec:R14'] / FAIL
hidden-gate: test_settle_reuses_calc_cut_qty_notes_clock / ['FR-126', 'spec:req-2', 'spec:req-4-4', 'spec:req-4-5', 'spec:req-9'] / FAIL
hidden-gate: test_builder_settle_ats_pass / ['FR-126', 'FR-128', 'AT-FR-126-a', 'AT-FR-126-b', 'AT-FR-126-c', 'AT-FR-126-d', 'AT-FR-126-e', 'AT-FR-128-a', 'AT-FR-128-b', 'spec:req-13', 'spec:ac-2'] / FAIL
hidden-gate: test_at_fr_126_a_gc16_literals / ['FR-126', 'AT-FR-126-a', 'GC-16', 'spec:ac-3'] / FAIL
hidden-gate: test_zero_write_ats_assert_every_table / ['FR-126', 'FR-128', 'AT-FR-126-b', 'AT-FR-126-e', 'AT-FR-128-b', 'spec:req-5', 'spec:ac-4'] / FAIL
hidden-gate: test_c_d_128a_asserts / ['FR-126', 'FR-128', 'AT-FR-126-c', 'AT-FR-126-d', 'AT-FR-128-a', 'spec:req-7', 'spec:req-9', 'spec:req-10', 'spec:ac-5', 'spec:ac-6', 'spec:ac-7'] / FAIL
hidden-gate: test_settle_extra_cases_present / ['FR-126', 'spec:req-6', 'spec:req-8', 'spec:req-13', 'txn:s5'] / FAIL
hidden-gate: test_router_holds_exactly_seven_routes / ['FR-126', 'FR-127', 'spec:req-4', 'spec:ac-3', 'lld:05-delta-v027-notes-s2', 'lld:05-delta-v027-layout-s5'] / FAIL
hidden-gate: test_builder_test_names_and_at_doc_comments / ['spec:req-13', 'spec:ac-5', 'spec:ac-6', 'AT-FR-126-a', 'AT-FR-127-a'] / FAIL
hidden-gate: test_mock_test_covers_routes_codes_and_zero_calls / ['FR-126', 'FR-127', 'spec:req-5', 'spec:req-9', 'spec:req-13', 'spec:ac-5', 'AT-FR-126-e'] / FAIL
hidden-gate: test_at_tests_assert_golden_values / ['FR-126', 'FR-127', 'AT-FR-126-a', 'AT-FR-127-a', 'spec:req-13'] / FAIL
hidden-gate: test_openapi_schemas_money_strings_status_no_tax / ['FR-127', 'FR-129', 'spec:req-12', 'spec:ac-7', 'lld:05-delta-v027-notes-s3', 'contract:00-contracts-api-s1'] / FAIL
hidden-gate: test_wire_notes_binary_green / ['FR-126', 'FR-127', 'spec:ac-5', 'spec:ac-6'] / FAIL
hidden-gate: test_module_doc_cites_frs_and_lld / ['FR-126', 'FR-128', 'F12', 'spec:req-1'] / FAIL
hidden-gate: test_router_holds_only_two_port_handles_no_cache / ['FR-126', 'AT-FR-126-c', 'spec:req-2', 'spec:ac-7'] / FAIL
hidden-gate: test_no_m20_open_no_write_or_post_handles / ['FR-128', 'AT-FR-128-b', 'layout:§1', 'spec:req-6', 'spec:ac-5'] / FAIL
hidden-gate: test_at_fr_126_b_cut_opens_settle_ask_only / ['FR-126', 'AT-FR-126-b', 'spec:req-3', 'spec:req-9'] / FAIL
hidden-gate: test_at_fr_126_b_open_error_unchanged_zero_m20 / ['FR-126', 'AT-FR-126-b', 'spec:req-3'] / FAIL
hidden-gate: test_at_fr_126_c_new_ask_per_settle_no_cached_confirm / ['FR-126', 'AT-FR-126-c', 'spec:req-2', 'spec:req-4', 'spec:ac-7'] / FAIL
hidden-gate: test_at_fr_128_a_handoff_sender_x_not_confirmer / ['FR-128', 'AT-FR-128-a', 'spec:req-3', 'spec:req-4', 'spec:req-7', 'spec:ac-6'] / FAIL
hidden-gate: test_at_fr_128_b_no_answer_no_confirm_no_post / ['FR-128', 'AT-FR-128-b', 'spec:req-3', 'spec:req-6'] / FAIL
hidden-gate: test_settle_prem_confirm_error_no_m20_fallback / ['FR-126', 'F12', 'spec:req-4', 'spec:assumption-3', 'spec:ac-3'] / FAIL
hidden-gate: test_builder_qty_cut_tests_green_with_never_expectations / ['AT-FR-126-b', 'AT-FR-126-c', 'AT-FR-128-a', 'AT-FR-128-b', 'spec:req-9', 'spec:ac-2', 'spec:ac-3', 'spec:ac-5'] / FAIL
hidden-gate: test_at_fr_124_a_future_before_due_day / ['FR-124', 'AT-FR-124-a', 'spec:req-1', 'spec:req-2', 'spec:req-3', 'spec:ac-1'] / FAIL
hidden-gate: test_at_fr_124_b_due_on_and_after_day / ['FR-124', 'AT-FR-124-b', 'spec:req-2', 'spec:req-3', 'spec:ac-2', 'spec:assumption-is-due-inclusive'] / FAIL
hidden-gate: test_at_fr_124_c_empty_date_hold_and_ask / ['FR-124', 'AT-FR-124-c', 'B9', 'spec:req-1', 'spec:req-2', 'spec:ac-3'] / FAIL
hidden-gate: test_at_fr_126_d_partial_cut_newest_first / ['FR-126', 'AT-FR-126-d', 'ADR-005', 'spec:req-9', 'spec:ac-4', 'spec:assumption-smallest-reversal'] / FAIL
hidden-gate: test_cut_skips_delivered_and_reversed_rows / ['FR-126', 'ADR-005', 'spec:req-5', 'spec:req-9', 'spec:assumption-billed-reversible', 'spec:assumption-delivered-qty'] / FAIL
hidden-gate: test_at_fr_126_e_refusals_zero_writes / ['FR-126', 'AT-FR-126-e', 'contract:errors-toml-1001-2005', 'spec:req-9', 'spec:ac-5', 'spec:assumption-cut-above-qty'] / FAIL
hidden-gate: test_cut_row_cap_32 / ['FR-126', 'F3', 'spec:req-4', 'spec:req-9', 'spec:ac-6', 'spec:assumption-row-cap-validation'] / FAIL
hidden-gate: test_cut_call_order_and_error_passthrough / ['FR-126', 'contract:errors-toml-2001-9001-1003', 'spec:req-7', 'spec:req-9', 'spec:ac-7'] / FAIL
hidden-gate: test_cut_fence_lock_order / ['FR-126', 'contract:05-delta-v027-txn-s1-lock-order', 'spec:req-13', 'spec:req-15', 'spec:ac-9'] / FAIL
hidden-gate: test_cut_fence_recheck_released_locked / ['FR-126', 'contract:errors-toml-2005', 'spec:req-12', 'spec:req-15', 'spec:ac-10', 'spec:assumption-fence-row-recheck'] / FAIL
hidden-gate: test_at_fr_125_a_blank_silver_ceil_30kg / ['FR-125', 'AT-FR-125-a', 'GC-17', 'spec:req-2.6', 'spec:req-5'] / FAIL
hidden-gate: test_gc17_peti_955_960_961 / ['FR-125', 'GC-17', 'issue:tests-first-gc17_peti_955_960_961', 'spec:ac-3'] / FAIL
hidden-gate: test_at_fr_125_b_entered_count_wins_as_is / ['FR-125', 'AT-FR-125-b', 'spec:req-2.5', 'spec:assumption-4'] / FAIL
hidden-gate: test_at_fr_125_c_gold_no_peti_none / ['FR-125', 'AT-FR-125-c', 'SC-15', 'spec:req-2.2', 'spec:ac-4', 'spec:assumption-3'] / FAIL
hidden-gate: test_at_fr_125_e_qty_zero_or_negative_rejected / ['FR-125', 'AT-FR-125-e', 'issue:scope-qty-0-or-less-rejected', 'spec:req-2.1', 'spec:ac-5', 'spec:assumption-6'] / FAIL
hidden-gate: test_entered_zero_and_bad_package_qty_rejected / ['FR-125', 'spec:req-2.3', 'spec:req-2.4', 'spec:ac-5', 'spec:assumption-3'] / FAIL
hidden-gate: test_peti_size_read_from_package_qty_not_hardcoded / ['FR-125', 'contract:sql/0001-package_qty', 'spec:summary-package_qty', 'spec:assumption-1', 'spec:assumption-2'] / FAIL
hidden-gate: test_at_fr_125_d_exact_ceiling_sweep_u32_and_overflow / ['FR-125', 'AT-FR-125-d', 'spec:req-2.6', 'spec:assumption-5'] / FAIL
hidden-gate: test_recompute_after_cut_pure_no_state / ['FR-125', 'contract:04-lld-05-layout-s2-M10-recompute-after-cut', 'spec:req-3'] / FAIL
hidden-gate: test_signature_single_pub_fn_and_module_doc / ['FR-125', 'spec:req-1', 'spec:req-3', 'spec:ac-2'] / FAIL
hidden-gate: test_src_rules_pure_integer_no_panic_no_hardcoded_30kg / ['FR-125', 'spec:req-2.6', 'spec:req-3', 'spec:req-4', 'spec:ac-5', 'spec:ac-6', 'spec:assumption-1', 'spec:assumption-2'] / FAIL
hidden-gate: test_builder_peti_tests_green_named_and_workspace_checks / ['AT-FR-125-a', 'AT-FR-125-b', 'AT-FR-125-c', 'AT-FR-125-d', 'AT-FR-125-e', 'issue:tests-first', 'issue:gate-cargo-check-workspace', 'spec:req-5', 'spec:ac-1'] / FAIL
hidden-gate: test_at_fr_124_a_future_sale_zero_bars / ['FR-124', 'AT-FR-124-a', 'SC-15', 'spec:req-6', 'spec:ac-2'] / FAIL
hidden-gate: test_at_fr_124_b_delivery_day_allot / ['FR-124', 'AT-FR-124-b', 'spec:req-6', 'spec:ac-3'] / FAIL
hidden-gate: test_at_fr_124_c_before_due_zero_writes / ['FR-124', 'AT-FR-124-c', 'spec:req-6', 'spec:req-7', 'spec:ac-4'] / FAIL
hidden-gate: test_past_due_still_allottable / ['FR-124', 'G13', 'spec:req-2', 'spec:ac-5', 'spec:assumption-due-lte'] / FAIL
hidden-gate: test_hold_no_date_never_eligible / ['FR-124', 'G13', 'B9', 'spec:req-2', 'spec:req-6', 'spec:ac-6'] / FAIL
hidden-gate: test_skip_reason_precedence_and_not_found / ['FR-124', 'spec:req-6-precedence', 'spec:req-7'] / FAIL
hidden-gate: test_ist_boundary_not_utc / ['FR-124', 'G13', 'spec:ac-8'] / FAIL
hidden-gate: test_each_run_rereads_today_no_cache / ['FR-124', 'spec:req-6', 'spec:ac-9', 'idempotency'] / FAIL
hidden-gate: test_is_due_pure / ['FR-124', 'spec:req-2', 'spec:ac-10'] / FAIL
hidden-gate: test_m16_due_three_parts_in_order_stable / ['FR-124', 'FR-118', 'SC-15', 'spec:req-2', 'spec:ac-4'] / FAIL
hidden-gate: test_m16_at_fr_124_a_future_no_packing_list / ['FR-124', 'AT-FR-124-a', 'AT-FR-124-c', 'SC-15', 'spec:req-2', 'spec:ac-4'] / FAIL
hidden-gate: test_m16_at_fr_124_a_hold_no_packing_list / ['FR-124', 'AT-FR-124-a', 'SC-15', 'spec:req-2', 'spec:ac-4'] / FAIL
hidden-gate: test_m16_not_due_omission_never_missing / ['FR-124', 'FR-118', 'BLOCKED_DO', 'spec:req-2', 'spec:ac-4'] / FAIL
hidden-gate: test_m16_due_missing_parts_in_pack_order / ['FR-118', 'FR-124', 'spec:req-2', 'spec:ac-4'] / FAIL
hidden-gate: test_m20_at_fr_124_a_no_ask_without_packing_list / ['FR-124', 'AT-FR-124-a', 'SC-15', 'spec:req-3'] / FAIL
hidden-gate: test_m20_at_fr_124_c_before_due_zero_writes / ['FR-124', 'AT-FR-124-c', 'SC-15', 'spec:req-3'] / FAIL
hidden-gate: test_m20_due_opens_once_file_kind / ['FR-124', 'SC-15', 'spec:req-3', 'spec:ac-6'] / FAIL
hidden-gate: test_m20_packing_list_any_position_into_string / ['FR-124', 'spec:req-3'] / FAIL
hidden-gate: test_m20_open_error_unchanged_no_retry / ['FR-124', 'VERSION_STALE', 'spec:req-3'] / FAIL
hidden-gate: test_builder_named_tests_pass / ['AT-FR-124-a', 'AT-FR-124-c', 'spec:req-5', 'spec:ac-2', 'spec:ac-3'] / FAIL
hidden-gate: test_builder_tests_kill_mutants / ['AT-FR-124-a', 'AT-FR-124-c', 'spec:req-5'] / FAIL
hidden-gate: test_source_pure_no_dates_docs / ['FR-124', 'SC-15', 'spec:req-2', 'spec:req-3', 'spec:req-4', 'spec:ac-5', 'spec:ac-6'] / FAIL
hidden-gate: test_at_fr_126_a_gc16_whole_intent / ['FR-126', 'AT-FR-126-a', 'GC-16', 'spec:R1', 'spec:R2', 'spec:AC1'] / FAIL
hidden-gate: test_at_fr_126_d_partial_cut_qty_35_not_25_or_60 / ['FR-126', 'AT-FR-126-d', 'spec:R5', 'spec:R9', 'spec:AC2'] / FAIL
hidden-gate: test_ac3_free_text_wordings_same_intent / ['FR-126', 'SC-16/B3', 'spec:R3', 'spec:R5', 'spec:R7', 'spec:AC3'] / FAIL
hidden-gate: test_every_listed_word_any_case_any_position / ['FR-126', 'SC-16/B3', 'spec:R3', 'spec:R7'] / FAIL
hidden-gate: test_qty_units_decimals_and_repeats / ['FR-126', 'spec:R4'] / FAIL
hidden-gate: test_rate_markers_formats_paise_and_fallback / ['FR-126', 'spec:R5', 'spec:R6'] / FAIL
hidden-gate: test_unsure_cases_exact_order_no_guess / ['FR-126', 'spec:R4', 'spec:R5', 'spec:R6', 'spec:R8', 'spec:AC4'] / FAIL
hidden-gate: test_overflow_and_long_digit_runs_no_panic / ['FR-126', 'spec:R4', 'spec:R5', 'spec:R10', 'spec:AC6'] / FAIL
hidden-gate: test_non_cut_none_and_4096_byte_limit / ['FR-126', 'FR-48', 'spec:R3', 'spec:R10', 'spec:AC5'] / FAIL
hidden-gate: test_party_raw_leftover_and_ctx / ['FR-126', 'spec:R2', 'spec:R7'] / FAIL
hidden-gate: test_fuzz_invariants_never_panic / ['FR-126', 'spec:R2', 'spec:R4', 'spec:R5', 'spec:R7', 'spec:R8', 'spec:R10', 'spec:AC6'] / FAIL
hidden-gate: test_builder_named_tests_and_proptest / ['AT-FR-126-a', 'AT-FR-126-d', 'spec:R11', 'spec:AC1', 'spec:AC2', 'spec:AC3', 'spec:AC6'] / FAIL
hidden-gate: test_builder_tests_kill_mutants / ['AT-FR-126-a', 'AT-FR-126-d', 'spec:R11', 'spec:AC1', 'spec:AC2', 'spec:AC3', 'spec:AC4', 'spec:AC5', 'spec:AC6'] / FAIL
hidden-gate: test_source_lints_doc_wordlist_lazylock_clippy / ['FR-126', 'spec:R3', 'spec:R10', 'spec:R12', 'spec:AC7', 'spec:AC10'] / FAIL
hidden-gate: test_owned_paths_contracts_untouched_and_evidence / ['FR-126', 'spec:R13', 'spec:R14', 'spec:AC8', 'spec:AC9'] / FAIL
hidden-gate: test_api_exact_fields_empty_note_renders / ['FR-127', 'spec:req-2', 'spec:req-3'] / FAIL
hidden-gate: test_at_fr_127_a_dn_fields_and_pdf / ['FR-127', 'AT-FR-127-a', 'spec:req-6', 'spec:req-7', 'spec:req-8', 'spec:ac-2', 'spec:ac-8'] / FAIL
hidden-gate: test_at_fr_127_b_cn_fields_signed_amount_magnitude / ['FR-127', 'AT-FR-127-b', 'spec:req-6', 'spec:req-7', 'spec:ac-3', 'spec:assumption-amount-magnitude'] / FAIL
hidden-gate: test_at_fr_127_c_at_fr_129_a_no_tax_total_equals_amount / ['FR-127', 'FR-129', 'B6', 'AT-FR-127-c', 'AT-FR-129-a', 'spec:req-7', 'spec:req-9', 'spec:ac-4', 'spec:ac-5'] / FAIL
hidden-gate: test_mcx_paise_and_negative_diff_format / ['FR-127', 'spec:req-7'] / FAIL
hidden-gate: test_qty_trailing_zeros_and_units / ['FR-127', 'spec:req-8', 'spec:ac-8'] / FAIL
hidden-gate: test_type_status_note_no_verbatim_never_inferred / ['FR-127', 'spec:req-6', 'spec:out-of-scope-cn-dn-decision'] / FAIL
hidden-gate: test_supplied_strings_escaped_never_run / ['FR-127', 'spec:req-10', 'spec:ac-6'] / FAIL
hidden-gate: test_builder_note_pdf_tests_pass_and_bite / ['AT-FR-127-a', 'AT-FR-127-b', 'AT-FR-127-c', 'AT-FR-129-a', 'issue:tests-first', 'spec:req-11', 'spec:ac-2', 'spec:ac-3', 'spec:ac-4', 'spec:ac-5', 'spec:ac-6', 'spec:ac-7'] / FAIL
hidden-gate: test_at_fr_127_a_dn_view_14_fields_and_list_opens_row / ['FR-127', 'AT-FR-127-a', 'spec:req-3', 'spec:req-6', 'spec:req-8', 'spec:ac-7'] / FAIL
hidden-gate: test_at_fr_127_b_we_pay_cn_view_14_fields / ['FR-127', 'AT-FR-127-b', 'spec:req-6', 'spec:req-8'] / FAIL
hidden-gate: test_list_columns_order_one_row_per_note / ['FR-127', 'spec:req-5', 'spec:req-8', 'spec:req-10'] / FAIL
hidden-gate: test_superseded_cancelled_listed_amber_badges_api_order / ['FR-127', 'notes_list_view_states', 'spec:req-5', 'spec:req-8', 'spec:ac-9', 'lld:notes#3-status'] / FAIL
hidden-gate: test_filters_type_issuer_fy_empty_left_out / ['FR-127', 'notes_list_view_states', 'spec:req-5', 'lld:notes#2-GET-notes'] / FAIL
hidden-gate: test_index_exports_and_14_labels_plus_total_in_source / ['FR-127', 'spec:req-3', 'spec:req-14', 'spec:ac-4', 'spec:ac-7'] / FAIL
hidden-gate: test_builder_named_tests_green_and_build / ['AT-FR-127-a', 'AT-FR-127-b', 'AT-FR-129-a', 'notes_list_view_states', 'spec:req-11', 'spec:ac-2', 'spec:ac-3'] / FAIL
hidden-gate: test_sql_all_migrations_apply_in_order_with_0200_0201 / ['FR-127', 'spec:R3', 'spec:R4', 'spec:AC4', 'notes_crate_and_0200_0201_apply'] / FAIL
hidden-gate: test_at_fr_127_d_a_b_series_per_issuer_kind_fy_nulls_not_distinct / ['FR-127', 'AT-FR-127-d', 'spec:R3.1', 'spec:AC5a', 'spec:AC5b'] / FAIL
hidden-gate: test_at_fr_127_d_c_i_note_number_and_do_number_burn_never_reused / ['FR-127', 'AT-FR-127-d', 'spec:R3.6', 'spec:R4', 'spec:AC5c', 'spec:AC5i'] / FAIL
hidden-gate: test_at_fr_127_d_d_note_status_kind_direction_source_checks / ['FR-127', 'AT-FR-127-d', 'spec:R3.5', 'spec:AC5d'] / FAIL
hidden-gate: test_at_fr_127_d_e_f_one_issued_per_settlement_single_supersede / ['FR-127', 'AT-FR-127-d', 'spec:R3.5', 'spec:AC5e', 'spec:AC5f'] / FAIL
hidden-gate: test_at_fr_127_d_g_settlement_idempotent_ask_and_dup_key_immutable / ['FR-127', 'AT-FR-127-d', 'spec:R3.4', 'spec:AC5g'] / FAIL
hidden-gate: test_at_fr_127_d_h_ask_kind_settle_prem_plus_existing_eight / ['FR-127', 'AT-FR-127-d', 'spec:R3.2', 'spec:AC5h'] / FAIL
hidden-gate: test_schema_columns_types_nullability_fks_integer_money / ['FR-127', 'spec:R3.4', 'spec:R3.5', 'spec:R3.6', 'spec:R4'] / FAIL
hidden-gate: test_no_forbidden_content_and_untouched_constraints / ['FR-127', 'spec:R3.3', 'spec:AC7'] / FAIL
hidden-gate: test_lib_rs_skeleton_and_port_source_rules / ['FR-127', 'spec:R6', 'spec:R8', 'spec:AC2', 'spec:AC7'] / FAIL
hidden-gate: test_events_yaml_four_events_payload_columns / ['FR-127', 'spec:R9', 'spec:AC8'] / FAIL
hidden-gate: test_port_probe_object_safe_ids_calc_mocks / ['FR-127', 'spec:R6', 'spec:AC2', 'm38_port_amended_in_place'] / FAIL
hidden-gate: test_runner_c2_correct_and_broken_variants / ['FR-126', 'spec:req-11', 'spec:ac-8', 'txn:s4', 'g1_c2_order'] / FAIL
hidden-gate: test_race_target_named_tests_pass_or_d61_ignored_stable_5_runs / ['FR-126', 'AT-FR-126-c', 'spec:req-2', 'spec:req-4', 'spec:req-18', 'spec:ac-2', 'spec:ac-3'] / FAIL
hidden-gate: test_race_tests_force_interleavings_assert_codes_call_checker / ['FR-126', 'AT-FR-126-c', 'spec:req-3', 'spec:req-4', 'spec:req-5', 'spec:req-6', 'spec:req-7', 'spec:req-8', 'spec:req-9', 'spec:ac-4'] / FAIL
hidden-gate: test_gate_script_stdlib_limits_and_builder_unittests / ['FR-126', 'spec:R9', 'spec:R12', 'spec:AC4'] / FAIL
hidden-gate: test_bench_source_contract / ['FR-126', 'AT-FR-126-a', 'spec:R3', 'spec:R4', 'spec:R6', 'spec:R7', 'spec:R8', 'spec:R11', 'spec:AC3', 'spec:AC5'] / FAIL
hidden-gate: test_evidence_committed / ['AT-FR-126-a', 'settle_bench_gate_scripts_exist', 'spec:R13', 'spec:AC7', 'spec:AC11'] / FAIL
hidden-gate: test_gate_all_pass_report_values_and_configs / ['FR-126', 'spec:R9'] / FAIL
hidden-gate: test_gate_p99_limit_boundaries / ['FR-126', 'spec:R9', 'spec:R12', 'budgets:s2'] / FAIL
hidden-gate: test_gate_reps_rev32_and_outage_gates / ['AT-FR-126-a', 'spec:R9', 'spec:R12'] / FAIL
hidden-gate: test_selftest_named_checks_and_mutations / ['AT-FR-126-a', 'settle_bench_gate_scripts_exist', 'spec:R11', 'spec:AC2'] / FAIL
hidden-gate: test_bench_bad_flag_and_profile_none_outputs / ['FR-126', 'spec:R5', 'spec:R6', 'spec:R7', 'spec:R8', 'spec:AC9'] / FAIL
hidden-gate: test_gvps_run_sh_gate_and_injection / ['FR-126', 'AT-FR-126-a', 'spec:R5', 'spec:R6', 'spec:R10', 'spec:AC7'] / FAIL
hidden-gate: test_module_doc_deny_and_live_command / ['FR-124', 'FR-125', 'FR-126', 'FR-128', 'spec:R3', 'spec:R9', 'spec:AC12'] / FAIL
hidden-gate: test_ten_ats_ignored_with_exact_reason_and_annex_quote / ['AT-FR-124-a', 'AT-FR-124-b', 'AT-FR-124-c', 'AT-FR-125-a', 'AT-FR-126-a', 'AT-FR-126-b', 'AT-FR-126-c', 'AT-FR-126-d', 'AT-FR-128-a', 'AT-FR-128-b', 'spec:R8', 'spec:AC2', 'spec:out-of-scope'] / FAIL
hidden-gate: test_gc16_asserted_exactly_in_at_fr_126_a / ['FR-126', 'AT-FR-126-a', 'GC-16', 'spec:AC7'] / FAIL
hidden-gate: test_gc17_asserted_exactly_in_at_fr_125_a / ['FR-125', 'AT-FR-125-a', 'GC-17', 'spec:AC8'] / FAIL
hidden-gate: test_at_fr_128_a_mentions_sender_not_confirmer / ['FR-128', 'AT-FR-128-a', 'spec:AC9', 'spec:assumption-mention-text'] / FAIL
hidden-gate: test_stub_clock_and_isolation_per_at / ['FR-124', 'FR-126', 'FR-128', 'AT-FR-124-a', 'AT-FR-124-b', 'AT-FR-124-c', 'AT-FR-126-d', 'spec:R6', 'spec:AC10', 'spec:AC11', 'annex:fake-WA-bridge', 'annex:fake-clock'] / FAIL
hidden-gate: test_zero_writes_checked_over_http / ['AT-FR-124-c', 'AT-FR-126-b', 'AT-FR-126-c', 'AT-FR-128-b', 'spec:R7'] / FAIL
hidden-gate: test_live_ats_fail_against_fake_stacks / ['FR-124', 'FR-125', 'FR-126', 'FR-128', 'spec:R8', 'spec:R9', 'issue:tests-first'] / FAIL
```

# Tasks: toolaah v0.42 + v0.48 + v0.53 pending-delivery + v0.57 alloc-weight (U2.46-60, U3.27-31)
Writer: Nila. 03-12-26. W2 **59** active (U2.23 held), W3 +U3.22-31, **INDEX 221**.
v0.42 units (T046-T049, T127-T128): LLD `08-delta-v042-*.md` v0.4 **G4 PASS** (Indrajit R3); CR-031 filed (U1.85). v0.48 units (T050-T053, T129-T130): LLD `09-delta-v048-*.md` **v0.3** — **not fed until G4-delta v0.48 PASS**. v0.53+v0.57 units (T054-T060, T131): LLD `10-delta-v053-*.md` **v0.5** + `11-delta-v057-*.md` **v0.2** (HLD v057 **v0.6**) — **not fed until G4-delta v0.53+v0.57 PASS**. Do not file `U2.54*`–`U2.60*` / `U3.31*` until that PASS. **CR-034** Approved 18:41 (scope 23:27). **CR-035/036/037** Approved 23:41. **CR-038** Approved 23:42. CRs are not tasks here.
Checked by concatenating `02-prd.md`, `02-prd-channels.md`, `02-prd-booking.md`, `02-prd-invoice.md`, and `02-prd-reports.md` (FR-74, FR-142..162 live in the annexes) into a temp file, then `python3 /workspace/kitchen/tools/check_tasks.py 04-lld/tasks.md --prd <temp>`. Do **not** pass a single annex alone.
CR-033 (U1.85 hook) is approved (gates.md 09:05) and is not a task here. CR-034 (U1.41 stamp) is approved (18:41; scope amended 23:27) and is not a task here. CR-035/036/037 are Approved 23:41 and are not tasks here. CR-038 (U1.41 Rust revert + revert test only) is Approved 23:42 and is not a task here. **0213** (`contracts/sql/0213_revert_auto_closed_short.sql`) is owned by **U2.56** (T056), not by CR-038.
Same `[Pn]` runs in parallel (disjoint Files). A path ending in `/` owns everything under it.

- [ ] T046 [P1] [FR-142, FR-143, FR-145, FR-147, FR-148] U2.46 CR-030 SQL, events, paths, lock_order, feature flags
      Files: contracts/sql/0204_booking_post.sql, contracts/sql/0205_booking_post_guards.sql, contracts/events/booking_post.yaml, contracts/openapi/paths/booking_post.yaml, contracts/sql/lock_order.txt, crates/toolaah-core-bin/Cargo.toml, toolaah-wa-bridge/package.json, evidence/U2.46/
      Verify: cargo check --workspace
      Reads: 04-lld/08-delta-v042-data.md, 04-lld/08-delta-v042-layout.md

- [ ] T047 [P2] [FR-142, FR-143, FR-144, FR-145, FR-146, FR-147, FR-148] U2.47 booking_post FSM, path-aware F8 lints, classify-fail, ask-answer, unhanded-60s scan
      Files: crates/toolaah-outbox/src/booking_post/, crates/toolaah-outbox/tests/booking_post/, crates/toolaah-trade/src/booking_post_hook/, crates/toolaah-trade/tests/booking_post_hook/, crates/toolaah-notify/src/held_alert/, crates/toolaah-notify/tests/held_alert/, crates/toolaah-outbox/src/handoff/booking_post/, crates/toolaah-outbox/tests/handoff/booking_post/, evidence/U2.47/
      Verify: cargo test -p toolaah-outbox -- booking_post
      Reads: 04-lld/08-delta-v042-txn.md, 04-lld/08-delta-v042-data.md

- [ ] T049 [P2] [FR-145, FR-147] U2.49 two-phase send_log, restart rules, env guards, generic re-fetch skip
      Files: toolaah-wa-bridge/src/send_log/, toolaah-wa-bridge/test/send_log/, toolaah-wa-bridge/src/transport_guard/, toolaah-wa-bridge/test/transport_guard/, crates/toolaah-sheet/src/env_guard/, crates/toolaah-sheet/tests/env_guard/, crates/toolaah-core-bin/tests/env_guard.rs, evidence/U2.49/
      Verify: npm --prefix toolaah-wa-bridge test -- --test-name-pattern send_log
      Reads: 04-lld/08-delta-v042-budgets.md

- [ ] T048 [P3] [FR-143, FR-144, FR-146, FR-148, FR-149] U2.48 held list, clerk actions, SSE, unhanded and SEND_UNKNOWN banners, wire
      Files: crates/toolaah-core-bin/src/wire/booking_post.rs, crates/toolaah-core-bin/tests/wire_booking_post.rs, toolaah-ui/src/screens/held_posts/, toolaah-ui/tests/held_posts/, toolaah-ui/src/screens/post_banner/, toolaah-ui/tests/post_banner/, evidence/U2.48/
      Verify: cargo test -p toolaah-core-bin -- wire_booking_post
      Reads: 04-lld/08-delta-v042-api.md

- [ ] T127 [P4] [FR-142, FR-143, FR-144, FR-145, FR-146, FR-147, FR-148, FR-149] U3.27 e2e booking_post, lease-expiry-then-ack, thumbs-up after post, 3001/3006 faults
      Files: tests/e2e/booking_post/, evidence/U3.27/
      Verify: cargo test --test booking_post
      Reads: 04-lld/08-delta-v042-layout.md, 04-lld/08-delta-v042-budgets.md

- [ ] T128 [P4] [FR-143, FR-145, FR-147, FR-148] U3.28 model, raw-SQL R1-R25, pg_locks, bench_intent_txn and G7 benches
      Files: crates/toolaah-outbox/tests/raw_sql_constraints/, crates/toolaah-outbox/tests/booking_races/, ops/model-check-booking/, ops/bench/booking_post/, evidence/U3.28/
      Verify: cargo test -p toolaah-outbox -- raw_sql_constraints
      Reads: 04-lld/08-delta-v042-table.md, 04-lld/08-delta-v042-data.md


<!-- v0.48 U2.50-53 / U3.29-30 — not fed until G4 PASS -->

- [ ] T050 [P2] [FR-150, FR-151, FR-152, FR-153, FR-154, FR-155, FR-156] U2.50 CR-032 SQL events paths lock_order invoice dest_jid banner guards
      Files: contracts/sql/0206_invoice.sql, contracts/sql/0207_dest_jid_banner.sql, contracts/sql/0208_invoice_query_guards.sql, contracts/events/invoice.yaml, contracts/events/query_escalate.yaml, contracts/openapi/paths/invoice.yaml, contracts/openapi/paths/query_escalate.yaml, contracts/sql/lock_order.txt, evidence/U2.50/
      Verify: cargo check --workspace
      Reads: 04-lld/09-delta-v048-data.md, 04-lld/09-delta-v048-layout.md

- [ ] T051 [P3] [FR-150, FR-151] U2.51 query_escalate dest_jid handoff kind rule banner required no clerk resend
      Files: crates/toolaah-asks/src/query_escalate/, crates/toolaah-asks/tests/query_escalate/, crates/toolaah-outbox/src/query_escalate/, crates/toolaah-outbox/tests/query_escalate/, crates/toolaah-settings/src/dest_jid/, crates/toolaah-settings/tests/dest_jid/, crates/toolaah-outbox/src/handoff/query_escalate/, crates/toolaah-outbox/tests/handoff/query_escalate/, evidence/U2.51/
      Verify: cargo test -p toolaah-outbox -- query_escalate
      Reads: 04-lld/09-delta-v048-txn.md, 04-lld/09-delta-v048-table.md

- [ ] T052 [P3] [FR-152, FR-153, FR-154, FR-155, FR-156] U2.52 invoice first-CURRENT confirm DN adjust F8 lint
      Files: crates/toolaah-docs/src/invoice/, crates/toolaah-docs/tests/invoice/, crates/toolaah-notes/src/invoice_adjust/, crates/toolaah-notes/tests/invoice_adjust/, evidence/U2.52/
      Verify: cargo test -p toolaah-docs -- invoice
      Reads: 04-lld/09-delta-v048-txn.md, 04-lld/09-delta-v048-data.md

- [ ] T053 [P4] [FR-150, FR-151, FR-152, FR-156] U2.53 UI WA tap banner Supersede FR-156 prompt token actor wire
      Files: crates/toolaah-core-bin/src/wire/invoice.rs, crates/toolaah-core-bin/tests/wire_invoice.rs, crates/toolaah-core-bin/src/wire/query_escalate.rs, crates/toolaah-core-bin/tests/wire_query_escalate.rs, toolaah-ui/src/screens/invoice_supersede/, toolaah-ui/tests/invoice_supersede/, toolaah-ui/src/screens/query_escalate/, toolaah-ui/tests/query_escalate/, evidence/U2.53/
      Verify: cargo test -p toolaah-core-bin -- wire_invoice
      Reads: 04-lld/09-delta-v048-api.md

- [ ] T129 [P5] [FR-150, FR-151, FR-152, FR-153, FR-154, FR-155, FR-156] U3.29 e2e invoice query escalate 3001/3006 S111 82/83
      Files: tests/e2e/invoice_query/, evidence/U3.29/
      Verify: cargo test --test invoice_query
      Reads: 04-lld/09-delta-v048-layout.md, 04-lld/09-delta-v048-table.md

- [ ] T130 [P5] [FR-150, FR-151, FR-152, FR-153, FR-154, FR-155, FR-156] U3.30 model raw-SQL R1-R30 x100 first-CURRENT lock lint G7 benches
      Files: crates/toolaah-docs/tests/raw_sql_invoice/, crates/toolaah-docs/tests/invoice_races/, crates/toolaah-outbox/tests/raw_sql_query_escalate/, crates/toolaah-outbox/tests/query_escalate_races/, crates/toolaah-settings/tests/raw_sql_dest_jid/, ops/model-check-invoice/, ops/model-check-query/, ops/bench/invoice_query/, evidence/U3.30/
      Verify: cargo test -p toolaah-docs -- raw_sql_invoice
      Reads: 04-lld/09-delta-v048-table.md, 04-lld/09-delta-v048-data.md, 04-lld/09-delta-v048-budgets.md


<!-- v0.53+v0.57 U2.54-60 / U3.31 — not fed until G4 PASS; batch FR-157..162 -->

- [ ] T054 [P6] [FR-157, FR-158, FR-159, FR-56, FR-55, FR-74, FR-2, NFR-2] U2.54 pending-delivery view query route JID lookup 0209
      Files: contracts/sql/0209_trade_delivery_closed_short.sql, contracts/openapi/paths/pending_delivery.yaml, crates/toolaah-read/src/pending_delivery/, crates/toolaah-read/tests/pending_delivery/, crates/toolaah-party/src/jid_lookup/, crates/toolaah-party/tests/jid_lookup/, crates/toolaah-core-bin/src/wire/pending_delivery.rs, crates/toolaah-core-bin/tests/wire_pending_delivery.rs, evidence/U2.54/
      Verify: cargo test -p toolaah-read -- pending_delivery
      Reads: 04-lld/10-delta-v053-data.md, 04-lld/10-delta-v053-api.md

- [ ] T055 [P7] [FR-157, FR-56, FR-158, FR-159] U2.55 pending-delivery dashboard and WA render awaiting flag no date control
      Files: toolaah-ui/src/screens/pending_delivery/, toolaah-ui/tests/pending_delivery/, crates/toolaah-notify/src/pending_delivery/, crates/toolaah-notify/tests/pending_delivery/, evidence/U2.55/
      Verify: cargo test -p toolaah-notify -- pending_delivery
      Reads: 04-lld/10-delta-v053-api.md

- [ ] T057 [P8] [FR-159, FR-127] U2.57 short-settle FR-127 CN/DN note
      Files: crates/toolaah-notes/src/short_settle_note/, crates/toolaah-notes/tests/short_settle_note/, evidence/U2.57/
      Verify: cargo test -p toolaah-notes -- short_settle_note
      Reads: 04-lld/10-delta-v053-txn.md, 04-lld/10-delta-v053-budgets.md

- [ ] T056 [P8] [FR-56, FR-158, FR-159, FR-162, FR-55, FR-2] U2.56 carry-or-settle ask, FR-162 events, 0213 revert migration
      Files: contracts/sql/0210_carry_settle_ask.sql, contracts/sql/0212_extra_short_settlement_event.sql, contracts/sql/0213_revert_auto_closed_short.sql, crates/toolaah-delivery/src/carry_settle_ask/, crates/toolaah-delivery/tests/carry_settle_ask/, crates/toolaah-delivery/src/extra_short_settlement/, crates/toolaah-delivery/tests/extra_short_settlement/, crates/toolaah-notify/src/carry_settle_ask/, crates/toolaah-notify/tests/carry_settle_ask/, evidence/U2.56/
      Verify: cargo test -p toolaah-delivery -- carry_settle_ask
      Reads: 04-lld/10-delta-v053-txn.md, 04-lld/10-delta-v053-data.md

- [ ] T058 [P8] [FR-160, FR-161] U2.58 allocation package_qty stamp and commodity r3 CHECK
      Files: contracts/sql/0211_allocation_package_qty.sql, crates/toolaah-alloc/src/package_qty_stamp/, crates/toolaah-alloc/tests/package_qty_stamp/, evidence/U2.58/
      Verify: cargo test -p toolaah-alloc -- package_qty_stamp
      Reads: 04-lld/11-delta-v057-data.md

- [ ] T059 [P9] [FR-160, FR-161] U2.59 allocation-weight message body peti and gold
      Files: crates/toolaah-notify/src/alloc_weight/, crates/toolaah-notify/tests/alloc_weight/, evidence/U2.59/
      Verify: cargo test -p toolaah-notify -- alloc_weight
      Reads: 04-lld/11-delta-v057-data.md, 04-lld/11-delta-v057-api.md

- [ ] T060 [P9] [FR-162] U2.60 Extra/Short Settlement parse reject 2029
      Files: crates/toolaah-wa-parse/src/extra_short_settlement/, crates/toolaah-wa-parse/tests/extra_short_settlement/, crates/toolaah-core-bin/src/wire/extra_short_settlement.rs, crates/toolaah-core-bin/tests/wire_extra_short_settlement.rs, evidence/U2.60/
      Verify: cargo test -p toolaah-wa-parse -- extra_short_settlement
      Reads: 04-lld/11-delta-v057-api.md

- [ ] T131 [P10] [FR-157, FR-158, FR-159, FR-160, FR-161, FR-162, FR-56, FR-55, FR-127, NFR-2] U3.31 e2e 5-yr benches G7 report plus alloc-weight
      Files: tests/e2e/pending_delivery/, tests/e2e/alloc_weight/, ops/bench/pending_delivery/, ops/bench/short_settle/, crates/toolaah-read/tests/pending_delivery_g7/, crates/toolaah-read/tests/alloc_weight_g7/, evidence/U3.31/
      Verify: cargo test -p toolaah-read -- pending_delivery_g7
      Reads: 04-lld/10-delta-v053-layout.md, 04-lld/10-delta-v053-api.md, 04-lld/10-delta-v053-budgets.md, 04-lld/10-delta-v053-data.md, 04-lld/10-delta-v053-txn.md, 04-lld/11-delta-v057-layout.md, 04-lld/11-delta-v057-api.md, 04-lld/11-delta-v057-data.md

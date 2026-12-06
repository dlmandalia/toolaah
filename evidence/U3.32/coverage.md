# U3.32 coverage of G-61-1..14 and A1..A22

Where each FR-163 G7 condition (`04-lld/12-delta-v061-g7.md`, `12-delta-v061-g7b.md`) stands after
this pull request. This is **slice 1** of issue #596: the database-level tests in
`crates/toolaah-read/tests/delivery_net_g7/`, run as `toolaah_app`. It is not a full G7 pass. Items
marked follow-up go to two follow-up issues on the same owned paths: **e2e** =
`tests/e2e/delivery_net/` (the application transactions, including the R-9 bar of 1000 iterations
per concurrency scenario), **bench** = `ops/bench/delivery_net/`. A11 belongs to U2.61 and the R-3
lint to U2.65. Test names are under `delivery_net_g7::<module>::`.

| Item | Status | Where / what is left |
|---|---|---|
| G-61-1 | follow-up (bench) | 5-yr data + 50,000 nets, p95 / p99, EXPLAIN, `pg_locks` |
| G-61-2 | covered | `remainder::g61_2_remainder_property` (11 real nets + 10,000 cases), `g61_2_remainder_full_1e6` (10^6 cases), `g61_2_zero_w_and_negative_p_rejected` |
| G-61-3 | follow-up (e2e) | concurrent handover / pick / fix / credit / settle on one net, R-9 bar |
| G-61-4 | covered | `immut::g61_4_*` (8 tests); `g61_4_second_issued_note_per_net` is red (defects.md D1) |
| G-61-5 | partial: read part | `read::g61_5_members_pending_zero_and_fulfilled_gone` (pending 0 in Z / EF / CF / ST; FU leaves the live set, no double count). Left (e2e): the fill by a real later delivery, second handover on the key -> 2033 |
| G-61-6 | follow-up (bench) | hash-chain verify with K = 128 events, head-lock hold |
| G-61-7 | partial: working-line read part | `read::g61_7_working_line_identity` (9.7 / 0.1 / 0.2, identity exact). Left (e2e): golden Rs 400 CN, the 128-bit bill reference, the PRD FR-163 fixture, d = 0 no note, 2031 at pick |
| G-61-8 | follow-up (e2e) | two concurrent finals, 2033, 0 allocation writes |
| G-61-9 | follow-up (e2e) | non-final delivery: 0 net, 0 resid |
| G-61-10 | partial: raw part | `credit::g61_10_over_credit_and_non_member_credit`, `g61_10_alloc_view_executes_with_case`. Left (e2e): fix-then-link / link-then-fix, unlinked EF, second fix reply 2030 |
| G-61-11 | follow-up (e2e) | 1 line or 1 NET_EXTRA note, `xmin` unchanged, q2 either proof (the raw line guards are under A7 / A15) |
| G-61-12 | partial: raw part | `credit::g61_12_over_stamp_breaks_identity` (red: defects.md D2). Left (e2e): the settle amount on `net_short_e4`, the stamp written by the settle txn |
| G-61-13 | covered | `sums::g61_13_a4_net_sums_at_commit` |
| G-61-14 | partial: schema part | `link::g61_14_two_commodity_nets_one_invoice` (2 links, DO NOTHING retry, no unique on the root or `delivery_id`). Left (e2e): the 2 bills |
| A1 | follow-up (e2e) | partial credit -> price-diff pick -> settle |
| A2 | follow-up (e2e) | handover member extra, FR-55 lines |
| A3 | follow-up (e2e) | multi-trade credit, opposite trade order, R-9 bar; lint cases (U2.65) |
| A4 | covered | = G-61-13, `sums::g61_13_a4_net_sums_at_commit` |
| A5 | covered | `member::a5_member_insert_wrong_trade`, `a5_member_trade_key_update`, `a5_app_role_not_superuser_or_bypassrls` (the startup refusal in Rust is U2.61 defects item 2) |
| A6 | follow-up (e2e) | link of a net already linked to another root -> 500 + alert (the schema half is G-61-14) |
| A7 | partial: raw part | `link::a7_a15_invoice_line_on_issued_invoice` (raw INSERT / UPDATE / DELETE on an issued invoice). Left (e2e): = G-61-11, 0218 q2 accepting a line or an ISSUED NET_EXTRA note |
| A8 | covered | `credit::a8_insert_net_in_later_status`, `a8_concurrent_credits_never_exceed_cap` (forced + 20 races, not the R-9 ×1000 bar), `a8_credit_on_closed_status` |
| A9 | follow-up (e2e) | forced 0-row `net_fix` INSERT at pick; EXPIRED writer lint |
| A10 | follow-up (bench) | lock-hold table, K <= 4 and K = 128 |
| A11 | not this unit (U2.61) | `invoice_line.trade_id IS NULL` precheck; 0215 creates the table with the CHECK valid (U2.61) |
| A12 | covered (recorded) | scope-note.md lists CR-060..066 merge state with commit ids |
| A13 | follow-up (e2e) | concurrent issue vs fix / link ×100 |
| A14 | follow-up (e2e) | several credit rows per member, half-up rounding, checked cast |
| A15 | partial: raw line part | `link::a7_a15_invoice_line_on_issued_invoice` (per-trade line on an issued invoice passes; net line on unissued passes, on issued fails; UPDATE / DELETE fail). Left: the v048 + v053 invoice suites run green with all guards on (their own targets) |
| A16 | partial: (a) read part | `read::a16_shared_trade_shows_once`. Left (e2e): (a) total credit 0.2 not 0.4, extra billed once; (b) all of it |
| A17 | follow-up (e2e) | fix / link racing a supersede ×100 |
| A18 | follow-up (e2e) | NET_EXTRA note is a DN; NET_SHORT sign |
| A19 | partial: CHECK part | `sums::a19_net_e4_cap`, `a19_fix_rate_p_range`. Left (e2e): `x·r + 5000` checked ops in the bill path |
| A20 | partial: raw negative control | `member::a20_member_without_do_stamp`. Left (e2e): 2024 on a real handover |
| A21 | follow-up (e2e) | legacy CN / DN render, PDF, series goldens |
| A22 | follow-up (e2e) | carry after partial credit, col T text |

Also covered here: the scope check (gold, buy and non-DO deliveries: 0 net rows, `trade_delivery_v`
equal to the 0209 formula), `member::scope_gold_buy_non_do_unchanged`.

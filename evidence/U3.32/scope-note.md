# U3.32 scope note (slice 1 of issue #596)

This pull request adds `crates/toolaah-read/tests/delivery_net_g7/` and this evidence folder. No
product code, migration, view, trigger, `Cargo.toml` or `Cargo.lock` changes.

## Covered

The FR-163 G7 items that seeded rows and SQL run as `toolaah_app` can prove, against the merged
v061 schema: G-61-2 (remainder property, 10^6 cases), G-61-4, G-61-13 / A4, A5, A8 and A19 in full
or in their database part, and the raw or read parts of G-61-5, G-61-7, G-61-10, G-61-12, G-61-14,
A7 / A15, A16 (a) and A20, plus the gold / buy / non-DO scope check. `coverage.md` lists every item.

## Left to follow-up issues (same owned paths)

- `tests/e2e/delivery_net/`: everything that needs the application transactions (handover, fix,
  link, pick, settle, credit), the R-9 bar (1000 iterations, retry rate, wait p99), G-61-3, -8, -9,
  -11, the flow parts of -5, -7, -10, -12, -14, R-1, R-5, A1-A3, A6, A9, A13, A14, A16 (credit
  and b), A17, A18, A20 (2024 on a real handover), A21, A22.
- `ops/bench/delivery_net/`: G-61-1, G-61-6, A10 and every p50 / p99 / lock-hold record. No
  performance number is measured, asserted or recorded here.
- A11 is U2.61's; the R-3 lint is U2.65's.

## Name check (Q-1..Q-4) against the merged schema

The tests use the names as merged by U2.61 (`contracts/sql/0214_delivery_net.sql`,
`0215_net_ask_event_note.sql`, `0216_trade_delivery_v_net.sql`, `0217_delivery_net_alloc_v.sql`)
and CR-063 (`0218_extra_short_settlement_q2_net.sql`):

| LLD name | Real name on main | Used in |
|---|---|---|
| Q-1 "ISSUED" invoice | `invoice.issued_at IS NOT NULL` (0215); `invoice.status` stays RECEIVED / CURRENT / SUPERSEDED. Issued by the R-6 statement `UPDATE invoice SET status = 'CURRENT', is_current = true, chain_root_id = id, issued_at = clock_timestamp() … WHERE … AND issued_at IS NULL` | A7 / A15, G-61-14 |
| Q-2 DO of a released allocation | `allocation.do_id` (0215, stamped at release by CR-060) | every member fixture, A20 |
| Q-3 line's invoice | `invoice_line.invoice_id` (0215 creates `invoice_line`, ruling-0720); a net line has `net_id` + `amount_p`, a per-trade line `trade_id` + `rate_paise` | A7 / A15 |
| Q-4 net note tag | `note.net_kind` ('NET_EXTRA' / 'NET_SHORT', its own column); `note.kind` stays CN / DN | G-61-4 note |
| migrations `0214..0217` | `0214_delivery_net.sql`, `0215_net_ask_event_note.sql`, `0216_trade_delivery_v_net.sql`, `0217_delivery_net_alloc_v.sql` (`0214_note_settlement_nullable.sql` shares the prefix and sorts after it). The tests apply `contracts/sql/*.sql` in file-name order and name no file | harness |
| triggers, indexes, tokens | as guards §1 / §2: `trg_dn_insert`, `trg_dn_sums`, `trg_dnt_member`, `trg_trade_member_immut`, `trg_dnc_cap`, `trg_dn_transition`, `trg_net_immut`, `trg_inv_line_guard_ud`, `trg_inv_line_net_ins`; `ux_note_net_issued`, `ux_event_net`, `ux_ask_open_net`; `toolaah:net_immut`, `toolaah:net_sums`, `toolaah:invoice_issued` | all |
| unique key of a net | `delivery_net_do_party_side_commodity_key` | G-61-4 |
| CHECK names (auto) | `delivery_net_w_e4_check`, `delivery_net_trade_w_e4_check`, `delivery_net_net_e4_check`, `delivery_net_fix_rate_p_check`, `delivery_net_extra_check`; credit FK `delivery_net_credit_net_id_trade_id_fkey` | G-61-2, A19, G-61-10 |

## A12: merge state at build time (base origin/main 2dd3019)

| Unit | State | Commit |
|---|---|---|
| CR-060 (M18 net member stamp and ask) | merged | 1b1ef9d (merge train, branch 288-cr-060-m18-rework) |
| CR-061 (M00 F8 lock-order slot) | merged | a44803b (#601) |
| CR-062 (M26 consume the 0216 net term in the report) | **not merged**: issue #586 open, PR #640 draft | none |
| CR-063 (0218 q2 net id and expiry guard) | merged | c80de38 (#644) |
| CR-064 (R-6 issue stamp, net line) | merged | f6644f3 (#630) |
| CR-065 (FR-162 combined template) | merged | 3349ee6 (#609) |
| CR-066 (render the netted term) | merged | b78186b (merge train, PR #621) |
| U2.61 (0214-0217) | merged | 64fb6be (#633) |
| U2.62 / U2.63 / U2.64 / U2.65 | merged | 2c1cdaf (#634) / e8a898d (#637) / 571911c (#638) / f470a85 (#651) |

Because CR-062 is open, the FR-157 report (`REPORT_SQL` through `PgReportStore`) does not yet add
the net term (`pending_net::NET_TERM_SQL`); A16 and G-61-5 read the report as merged plus
`trade_delivery_v` (0216) and `delivery_net_alloc_v` (0217) directly. The Dipen G5 list (layout) is
recorded by the merger, not agent-approved.

## Notes

- G-61-2 says W = 0 and a negative P are "rejected by CHECK". W = 0 is (`delivery_net_w_e4_check`,
  `delivery_net_trade_w_e4_check`). A negative P on a live net needs `net_e4 > 0` with a live status;
  the BEFORE INSERT trigger `trg_dn_insert` rejects that row (`toolaah:net_immut`) before the CHECK
  `delivery_net_extra_check` is evaluated, and a credit past the short is `trg_dnc_cap`. The test
  asserts the trigger token and that the CHECK is present. Not a defect: both guards are in guards §1
  and data §1, and PostgreSQL runs BEFORE triggers first.
- The bulk G-61-2 cases run the view's own definition over session temp tables (README). The 11
  real nets read the view object.
- UPDATE / DELETE / TRUNCATE on the net children and `invoice_line` meet the REVOKE (`42501`) before
  the triggers; the tests assert `42501` (spec requirement 6) and that the triggers are enabled.

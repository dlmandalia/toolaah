# LLD W2/W3 delta v0.57: layout, units, owned paths v0.2, 03-12-26
Nila. Part of `11-delta-v057-*`. Batched with `10-delta-v053-*` **v0.5**. After v053 U2.54-57 + U3.31 (INDEX 218): this delta W2 **+3** (U2.58-60) → **59 active**; W3 unchanged; issues 218+3 = **INDEX 221**. `tasks.md` T058-T060, T131 extended, **not fed until G4-delta v0.53+v0.57 PASS**. HLD v0.6 §8: same pass as the v053 recheck. No new table. Combined multi-peti out of scope. CRs do not increment INDEX.

No W0/W1 `lib.rs` edits; new `src/<feat>/**` only. Every unit owns `evidence/<id>/**`.

**Takeovers:** none. Do not take `commit/**` (U1.23), `invoice/**` (U2.52), `extra_short/**` (U1.41), `future_gate/**` (U2.32), `event` W0 SQL, `lock_order.txt` (U0.13), `pending_delivery/**` (U2.54/55).

**CR-036** (U1.23, **Approved** 23:41): stamp `allocation.package_qty` at commit. **CR-037** (U2.52, **Approved** 23:41): EXTRA_BILLED, M3 first-and-only trade X, q2 WHEN-trigger (not FK). CR-034/035 **Approved** (18:41 / 23:41); **CR-038 Approved** 23:42 (revert #408). U3.31 G7 conditioned on these CRs landing (m7).

## Units
|id|title|mod|owned_paths|tests|budget|depends_on|
|---|---|---|---|---|---|---|
|U2.58|M12 stamp `package_qty`; r3 commodity CHECK|M12|`contracts/sql/0211_allocation_package_qty.sql`, `crates/toolaah-alloc/src/package_qty_stamp/**`, `crates/toolaah-alloc/tests/package_qty_stamp/**`|0211 order M4 (pre-check, add col, backfill silver, then commodity CHECK); stamp equals commodity at commit; render uses stamped qty only; legacy silver = peti (G7 5+legacy); gold seed NULL (G7 8)|in existing alloc txn p99 (no new lock)|W1, CR-036|
|U2.59|M22 alloc-weight message body|M22|`crates/toolaah-notify/src/alloc_weight/**`, `crates/toolaah-notify/tests/alloc_weight/**`|FR-160 sign rule; peti party lines; FR-161 signed diffs; gold: no peti, no per-bar (G7 3,4,8); q4 display_dp, no float|existing M22 class|U2.58|
|U2.60|M23/API FR-162 parse reject|M23|`crates/toolaah-wa-parse/src/extra_short_settlement/**`, `crates/toolaah-wa-parse/tests/extra_short_settlement/**`, `crates/toolaah-core-bin/src/wire/extra_short_settlement.rs`, `crates/toolaah-core-bin/tests/wire_extra_short_settlement.rs`|three templates accepted; any other text → 2029, 0 write|parse p99 5 ms ASSUME|U2.56|
|U3.31|+(this delta) G7 1–8|M36|adds `tests/e2e/alloc_weight/**`, `crates/toolaah-read/tests/alloc_weight_g7/**` (plus v053 paths)|HLD v0.6 G7 1–8; q1/q2; r2/r3; event UPDATE/DELETE as `toolaah_app`|with v053 G7|U2.56, U2.58, U2.59, U2.60, CR-036, CR-037|

U2.56 additionally owns `0212` and **`0213`** + `crates/toolaah-delivery/src/extra_short_settlement/**` (txn.md §6/§8; 0213 data-fix is U2.56, not CR-038). U3.31 remains one G7 unit for the batch (HLD: G7 with the FR-158/159 batch).

## Self-check
No new table; history = FR-2 event INSERT/SELECT, UPDATE/DELETE rejected · latest = max seq, index r1, appends under `trade FOR UPDATE` (r2) · later short after carry appends (23:35) · q1/q2/q4 · r3 package_name/qty CHECK · gold vs peti by `package_qty IS NOT NULL` · parse 2029 SoT in annex (pick refuse is **2030**) · both-direction raw-SQL as `toolaah_app` · F8 trade then note then ask then ledger_head/event · 8 KB cap · multi-peti undesigned.

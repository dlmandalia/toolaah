# LLD W2/W3 delta v0.57: alloc-weight API + FR-162 parse v0.2, 03-12-26
Nila. Siblings: `11-delta-v057-{data,layout}.md`. HLD **v0.6**, PRD v0.58. Codes in `00-error-codes-2.md` (SoT). Allocation message dest is existing LKS Delivery (M21/M22).

## 1 Allocation message body (M22, U2.59)
One WA/UI allotment body per existing path. Per-party lines as data.md §2. **Peti iff `allocation.package_qty IS NOT NULL`** (stamped; never read commodity at render, M4): include FR-161 per-bar signed diffs (data.md §3). Gold / stamp NULL: booked vs actual + EXTRA/SHORT only; **no** peti count, **no** 30 kg/peti, **no** FR-161 line (G7 8). No negative mix of token and sign. Qty format (m6): party EXTRA/SHORT trimmed; per-bar fixed 2 dp; ASCII `-`; rate `@1,52,000`; no float.

## 2 FR-162 visible field
Read latest = `event` with `object_type='trade'`, `action='extra_short_settlement'`, `object_id=trade.id`, **max `seq`** (index 0212, r1). Render the display template from `after` (structured kind/rate/inv), not stored display text. History list = all such events for the trade, by `seq` ascending (append-only; never overwritten).

## 3 Parse reject (M23 / API, U2.60)
A typed or imported string must match one of the three templates (data.md §4). Anything else → **400 2029** `EXTRA_SHORT_SETTLEMENT_INVALID`, 0 event, 0 denorm, no write. M18 does not take free text as SoT; it sets the kind when the FR-55/158/159 action commits.

## 4 FR map
|FR|API / data|unit|
|---|---|---|
|FR-160|party booked/actual/EXTRA or SHORT; peti vs gold by `package_qty`|U2.58, U2.59, U3.31|
|FR-161|per-bar signed diff, peti only; gold omits|U2.59, U3.31|
|FR-162|three kinds; event history; latest = max seq; parse 2029|U2.56, U2.60, U3.31|
|FR-55/158/159|same-txn writes; q1/q2 gating in `10-delta-v053-txn.md` §4/§6|U2.56, U2.52 hook|
|ADR-007 / NFR-11|stamp `package_qty`; bigint 1e-4; no float|U2.58, U2.59|

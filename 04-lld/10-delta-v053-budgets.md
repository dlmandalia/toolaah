# LLD W2/W3 delta v0.53: pending-delivery budgets, Linux+Windows v0.5, 03-12-26
Nila. Part of `10-delta-v053-*`. NFR-2: report p95 **<= 1 s** on 5-yr data, target HW, for **non-queued** runs (M2). If p95 > 1 s (all-party **or** party-filtered, n3): new ADR, not an ad-hoc index. `statement_timeout` and semaphore acquire cap are **2 s**. p50 / p99.9 **ASSUME, indicative, not a gate**. Report path is `READ ONLY` — p99 **includes** that read-only COMMIT; it does not take the 50 ms **write** COMMIT budget. Settle txn p99 **includes COMMIT**. No net I/O on the report. Linux (G-VPS PG) + Windows client: same HTTP/WA p99 (query on the VPS). Evidence: `evidence/U3.31/`, `U2.56/`, `U2.57/`, `ops/bench/pending_delivery/`, `ops/bench/short_settle/`.

## 1 Report component rows
|component|scope|p50|p99|p99.9 (indicative)|mem|
|---|---|---|---|---|---|
|M26 all-party query|GROUPING SETS, READ ONLY RR, no row locks, incl. COMMIT, 5-yr, **not queued**|200 ms|**1.5 s** (p95 **<= 1 s**)|2 s (timeout)|8 MB (in M26 64 MB)|
|M26 party-filtered query|same + `counterparty_id = $1` (n3)|150 ms|**1.5 s** (p95 **<= 1 s**)|2 s|8 MB|
|M26 semaphore|in-process, 2 permits; waiter acquire ≤ 2 s else 3007. **One core process serves M26** (C-053-2; else permits multiply)|—|2 s cap|—|0|
|M05 JID + dest_jid class|same RR txn, no locks, 0/1/N hits + R11b|2 ms|15 ms|40 ms|1 MB|
|M25 GET handler|param reject + actor + M26 + JSON|220 ms|1.6 s|2.1 s|in M25|
|M22 WA body / help|same snapshot, or grammar help, no second query|5 ms|30 ms|80 ms|in M22 2 MB|
|M32 dashboard render|sections / working / INCOMPLETE + awaiting flags / 'No date'|10 ms|50 ms|200 ms|in M32|
|3007 path|timeout or acquire > 2 s: abort, 0 partial|—|2 s cap|—|0|

Acquire: 6-conn read class, 2 s (01-budgets-edge M26). Named report benches: `bench_pending_delivery_all`, `_party` (n3), `_identity`, **`_burst20`** concurrent with `bench_supersede_txn` / `bench_escalate_txn` (M2: write p99 and head-hold stay in v0.48 gates; non-queued report p95 ≤ 1 s).

## 2 Settle / ask write rows (p99 includes COMMIT)
|component|scope|p50|p99|p99.9 (indicative)|mem|
|---|---|---|---|---|---|
|M18 post `carry_settle` ask|same txn as final-short delivery, unique OPEN ask, M22 post after COMMIT|20 ms|80 ms|150 ms|2 MB|
|M18+M38 short-settle txn|trade FOR UPDATE + re-read + stamp + FR-127 note + CAS ask, **incl. COMMIT**|80 ms|**150 ms** (head-hold **≤ 60 ms**; cap 150)|250 ms|8 MB|
|M18 carry pick txn|trade FOR UPDATE + re-read + CAS ask close, no stamp, **incl. COMMIT**|20 ms|80 ms|150 ms|2 MB|
|M38 short-note calc|U2.25 sign / half-up, goldens incl. Rs 400|0.3 µs|2 µs|10 µs|0.1 MB|

Named: `bench_short_settle_txn` (p50/p99/p99.9 + head-hold; Linux+Windows). Do not loosen 05-delta M38 invoice-settle gates; this is a distinct txn.

## 3 Allocation
No per-request heap beyond the request arena (F13). Qty as the existing numeric type (no floats, NFR-16).

## 4 Short-settle step table (m5)
p99 **150 ms** equals the M38 settle class cap (precedent); accepted for this settle txn only, not the 85 ms write gate. Split (p99, incl. in the 150): under-head **≤ 5 ms**; **2 RTs**; head-hold **≤ 60 ms**; series hold **≤ 75 ms**. Carry pick p99 80 ms stands. The 0212 q2/kind trigger on `event` runs under head hold — **measure** in `bench_short_settle_txn`. G7 records the step table.

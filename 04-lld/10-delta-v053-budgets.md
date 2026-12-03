# LLD W2/W3 delta v0.53: pending-delivery budgets, Linux+Windows v0.2, 03-12-26
Nila. Part of `10-delta-v053-*`. NFR-2: report p95 **<= 1 s** on 5-yr data, target HW, for **non-queued** runs (M2). If p95 > 1 s (all-party **or** party-filtered, n3): new ADR (stored open flag + partial index), not an ad-hoc index. `statement_timeout` and semaphore acquire cap are **2 s** (n2 / M2): greater than p99 so a passing p99 never hits 3007. p50 / p99.9 **ASSUME, indicative, not a gate**. This path is `READ ONLY` — it still COMMITs, but it does not take the 50 ms **write** COMMIT budget. p99 **includes** that read-only COMMIT. No net I/O. Linux (G-VPS PG) + Windows client: same HTTP/WA p99 (query on the VPS). Evidence: `evidence/U3.31/`, `ops/bench/pending_delivery/`.

## 1 Component rows
|component|scope|p50|p99|p99.9 (indicative)|mem|
|---|---|---|---|---|---|
|M26 all-party query|GROUPING SETS, READ ONLY RR, no row locks, incl. COMMIT, 5-yr, **not queued**|200 ms|**1.5 s** (p95 **<= 1 s**)|2 s (timeout)|8 MB (in M26 64 MB)|
|M26 party-filtered query|same + `counterparty_id = $1` (n3)|150 ms|**1.5 s** (p95 **<= 1 s**)|2 s|8 MB|
|M26 semaphore|in-process, 2 permits; waiter acquire ≤ 2 s else 3007|—|2 s cap|—|0|
|M05 JID + dest_jid class|same RR txn, no locks, 0/1/N hits + R11b|2 ms|15 ms|40 ms|1 MB|
|M25 GET handler|param reject + actor + M26 + JSON|220 ms|1.6 s|2.1 s|in M25|
|M22 WA body / help|same snapshot, or grammar help, no second query|5 ms|30 ms|80 ms|in M22 2 MB|
|M32 dashboard render|sections / working / flag / 'No date'|10 ms|50 ms|200 ms|in M32|
|3007 path|timeout or acquire > 2 s: abort, 0 partial|—|2 s cap|—|0|
|identity under writes|RR snapshot vs concurrent delivery COMMITs|—|same as M26 p99|—|—|

Acquire: 6-conn read class, 2 s (01-budgets-edge M26).

**Named benches (U3.31):** `bench_pending_delivery_all`, `bench_pending_delivery_party` (n3), both 5-yr, record p50/p95/p99; `bench_pending_delivery_identity` (grand==SUM under concurrent writes); **`bench_pending_delivery_burst20`** (M2: 20 concurrent report starts, semaphore=2). EXPLAIN of both plans in evidence.

## 2 Allocation
No per-request heap beyond the request arena (F13). Row streaming; cap the result `Vec` by grouping-set cardinality. Qty as the existing numeric type (no floats, NFR-16).

## 3 Timeout, semaphore, and write-path gates (M2)
p95 gate 1 s < p99 1.5 s < 2 s timeout/acquire. A passing non-queued bench never trips 3007. The timeout test **forces** a slow plan / low timeout and checks 503, retry text, FR-2, empty body (n2). The acquire-miss test fills both permits and asserts the third waiter > 2 s gets 3007, no partial.

**`bench_pending_delivery_burst20` must run concurrently** with `bench_supersede_txn` and `bench_escalate_txn` (v0.48). Write-path **p99** and **head-hold p99** must stay inside those units' gates (supersede/escalate p99 ≤ 85 ms, cap 150 ms, head-hold ≤ 60 ms — `09-delta-v048-budgets.md`). Report p95 ≤ 1 s still applies to **non-queued** report runs in the same evidence pack.

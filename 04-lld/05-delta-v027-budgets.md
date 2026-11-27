# LLD delta v0.27: M38 budgets, F3 steps, U3.24 hook (G4) v0.1, 27-11-26
Nila. Sources: delta v0.3 §2.3, §3 G7, Closeout R2-3 / C-1, NFR-18, G-VPS (RTT p99 40 + fsync p99 10). Existing M09/M10/M18/M15/M20 rows in `01-budgets-*.md` are unchanged except the additive rows below. p99 figures with a source are HLD; p50/p99.9 without a source are **ASSUME**, scaled, and **U3.24 measures** them (do not treat ASSUMEs as frozen).

## 1 F3 step budget (p99 ms, warm, VPS at G-VPS limits)
|step|p99 ms|source|
|---|---|---|
|pool acquire|10|delta §2.3|
|fence (`msg_claim` + attempt_id)|2|§2.3|
|trade lock + already-settled + F6 version|1|§2.3 / R2-1|
|alloc + set-based qty-down (<= 32)|10|§2.3|
|series upsert+lock|2|§2.3|
|settlement+note+note_number one CTE|3|§2.3|
|ask ANSWERED CAS|1|§2.3|
|claim DONE (before head)|1|R2-3|
|under head, **2 RTs** (C-1): RT1 `prev_hash` FOR UPDATE; app hash < 1 ms; RT2 events+head+outbox CTE|<= 5 (cap)|C-1; was "5" as one CTE in §2.3|
|COMMIT wait|<= 50|G-VPS 40+10; §2.3|

Targets (HLD): **head hold p99 <= 60**, series-row hold p99 <= 75, **txn p99 <= 150 excl. queue**. Closeout arithmetic: 10+2+1+10+2+3+1+1+5+50 = 85 <= 150; under head 5+50 = 55 <= 60. C-1 keeps the 5 ms under-head cap with 2 RTs (still <= 3). `lock_timeout` 1 s / head 2 s / pool 1 s -> 3004 + rollback, no number.

### 1b Edit/cancel steps (G6; no series lock)
|step|p99 ms|source|
|---|---|---|
|pool acquire|10|same as settle|
|fence (`msg_claim` + attempt_id)|2|G6|
|`settlement FOR SHARE` + `note FOR UPDATE` + If-Match + `status='ISSUED'` recheck (G11)|1|G6, G11|
|`rev=max+1`; UPDATE vN -> SUPERSEDED first, then INSERT ISSUED or CANCELLED (G11-R/C)|3|G6, G11-R|
|claim DONE (before head)|1|R2-3|
|under head, same C-1 2 RTs|<= 5|C-1|
|COMMIT wait|<= 50|G-VPS|
Sum unchanged: 10+2+1+3+1+5+50 = 72 <= 150; head 5+50 = 55 <= 60 (same statement count, order swap only; still 2 RTs under head). U3.24 measures this path too.

## 2 M38 module rows (additive)
|id|op measured|p50|p99|p99.9|mem|basis|
|---|---|---|---|---|---|---|
|M38 calc|pure `calc` (sign, half-up rupee, goldens incl. CN .50)|0.3 µs|2 µs|10 µs|0.1 MB|ASSUME same class as M07; zero heap, i128 on stack; U2.25 `bench_notes_calc`|
|M38 settle|confirm txn, excl. queue wait, <= 32 reversals|80 ms|**150 ms**|250 ms|8 MB|p99 delta §2.3; p50/p99.9 ASSUME; DTO in request arena (F13); U3.24|
|M38 head hold|2 RTs + COMMIT wait|55 ms|**60 ms**|80 ms|n/a|p99 NFR-18 / §2.3; p50/p99.9 ASSUME; U3.24 splits RT1, RT2, COMMIT|
|M38 series hold|upsert+lock until COMMIT return|40 ms|**75 ms**|100 ms|n/a|p99 §2.3; p50/p99.9 ASSUME; U3.24|
|M38 note edit/cancel|txn excl. queue (no series.next_no)|80 ms|150 ms|250 ms|4 MB|p99 cap = settle; steps §1b sum 72; p50/p99.9 ASSUME; U3.24|
|M15 note PDF|typst CN/DN, post-COMMIT outbox|300 ms|1.5 s|3 s|128 MB|existing M15 row; kind CREDIT_NOTE\|DEBIT_NOTE; not in settle txn|

RSS: M38 adds 0 MB to the core 665 MB budget (W2/W3 add 0; crate is in-process with core-bin, counted in M37 80 MB base until U3.24 says otherwise — ASSUME).

## 3 M09 / M10 / M18 / M20 additive ops (host rows stay)
|id|op|p50|p99|p99.9|mem|basis|
|---|---|---|---|---|---|---|
|M09 cut_qty|set-based qty-down, <= 32 rows (inside settle txn)|4 ms|**10 ms**|20 ms|in M09 16 MB|p99 §2.3 step; p50/p99.9 ASSUME; U2.30 / U3.24|
|M09 is_due|pure `today_ist` vs `promised_date`|0.2 µs|1 µs|5 µs|0|ASSUME; one DB IST date per run, logged (F16)|
|M10 peti_count|`ceil(kg/30)` silver only; 0 for gold|0.2 µs|1 µs|5 µs|0|ASSUME; U2.31 unit test 955/960/961 kg = 32/32/33 (FR-125)|
|M18 cut_fence|`trade FOR SHARE` (no trade write, G12) + alloc FOR UPDATE + recheck|1 ms|2 ms|5 ms|in M18 4 MB|ASSUME; does not change M18 60/200/400 ms row; U3.23 handover-vs-cut|
|M20 open settle_prem|ask-only txn (FR-5)|15 ms|60 ms|150 ms|2 MB|existing M20 row; `settle_prem` answers are **not** M20's answer txn (F12)|
|M16 do `-Rn`|edit/cancel txn, excl. queue (uses `do_number`; no `series.next_no`)|80 ms|150 ms|250 ms|4 MB|same head cap as notes edit §1b (72 / 55); p50/p99.9 ASSUME; U2.38 / U3.24|

## 4 U3.24 bench hook (F3, C-1, G7)
`ops/bench/settle/**` + `crates/toolaah-notes/benches/settle.rs`, driven on the pinned bench host with VPS at gate limits (direct, no DERP). Records, per txn: pool, fence, trade+F6, alloc, series, settle CTE, ask CAS, claim DONE, **head RT1 ms, head RT2 ms, under-head sum, COMMIT wait, head hold, series hold, txn**. Gates: under-head p99 <= 5 ms and 2 RTs; head hold p99 <= 60; txn p99 <= 150; series p99 <= 75; 32-reversal worst case included. Also under F17 burst (20 saves + 1 re-allot + 2 settles): UI save p99 <= 500 unchanged. n >= 10 interleaved reps; `latency_gate.py` output in `evidence/U3.24/`. Outage configs: BEGIN -> 3001 QUORUM_LOST (HTTP 503), 0 writes; in-flight COMMIT -> 3006 HELD, retry yields exactly one settlement/note. C-2 is a correctness test in U3.23, not a latency gate.

## 5 Open items (LLD)
- **B1 CLOSED (D-631, Lakshmana 19:57):** issuer = booking/invoice GST company, else Settings `default_issuer`; tests use the real rule (no fixture); notes §4.
- **B6 CLOSED (D-630, Lakshmana 18:49):** `ISSUED|SUPERSEDED|CANCELLED`, no DRAFT (notes §3). No GST/TDS (plain amount, no M08).
- Business still open (HLD §5): WA words later in Settings (B3, non-blocking); buy-side cut formula; several sq-off fills (v1: one rate).
- D-60x/61x/62x **accepted** (pending Indrajit G4-delta). Issue INDEX 192: Lakshmana files; this LLD does not write `tasks.md` or `build-start/issues/`.
- p50/p99.9 ASSUMEs above, pending U3.24.

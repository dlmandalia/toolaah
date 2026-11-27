# toolaah HLD part: delta v0.27 (SC-15..17, FR-124..128) (G3-delta) v0.4, 27-11-26
Part of `03-hld.md`. Vishwakarma. PRD v0.27, 18:20 rulings, Indrajit R1+R2, G10. ADR-020. Log D4.

## 1 Additive only (T4)
W0 (`contracts-v1`) and W1 are untouched. **CR-027** (M00; `contracts-v1.1`): new files only — `paths/notes.yaml` (+ `$ref`), `sql/0200_note.sql`, event schemas, `qty_cut` intent, ask `settle_prem`, ports, `hot-paths.toml` += `toolaah-notes`, workspace member + **M38 crate** (own `lib.rs` only). **No `mod`/stub/`lib.rs` edits in W1 crates.** Those go in **U2.37** after W1 closes; U2.25-36 then fill the stubs. Single writer (ADR-003), Rust, no env, API-first, one txn (ADR-017).

## 2 Design (18:20 rulings)
**SC-15 (FR-124, FR-125, B7, B9, F16).** Sale with `promised_date` (IST) later than today = FUTURE: no allocation, no packing-list part, no pack-list ask. Empty date is not allowed: hold + ask (B9). Pure `is_due` in M09; Trade DTO adds optional `due_state` DUE|FUTURE|HOLD. `today_ist` = one DB `(now() AT TIME ZONE 'Asia/Kolkata')::date` per run, logged (F16, R2-4). M12 skips FUTURE (index `(promised_date) WHERE side='sell' AND NOT void`; G4; query adds `<= today_ist`). M16 omits the pack-list part; M20 does not open a pack-list ask. Units as booked (silver kg, gold g). `peti_count` = `ceil(kg/30)` **silver only**, recomputed on new kg after a cut; gold has no peti. Short-weight credits are out of v1 (B7).

**SC-16 (FR-126, B2, B3, B4).** No separate buy trade. Settlement is on the cut trade: **new kg + cut kg + MCX squared-off rate + note** (B2). v1 has **no fixed WA words** (B3): parser reads free text; bot confirms in the group before applying; words later in Settings (Dipen, open, non-blocking). Ask `settle_prem` (Q-nnn). Payload: trade id, `trade.version` (F6), qty, sq-off MCX, cut msg id (data; null for a UI cut), sender X. **Zero business writes before the answer** (FR-5) except the ask. Premium is asked every time, never assumed. UI `POST /v1/trades/{id}/qty-cut` -> 202 `{ask}` waits for the same group confirm.

Calc (pure, before BEGIN, F10): paise `i64`, qty 1e-4; `diff/kg = sell_net - buyback_net` (each = MCX + prem, M07); `amount = qty x diff` in `i128`. Round **|amount| half-up to the nearest rupee, then apply the sign** (B4, F13). Goldens: 35,455 DN; CN .50-paise (U2.25). **diff = 0: no note, log only** (settlement row, no number). diff > 0 -> DN (party pays); < 0 -> CN (we pay). Qty-down = existing M09 path (ADR-005 §2) as **one set-based UPDATE, <= 32 alloc rows** (F3); blocked below `delivered_peti`. Issued DO: **vN+1 (`-Rn`) and re-allot are post-COMMIT outbox jobs**, not in the settle txn (F10, F14). **No GST/TDS on CN/DN in v1** (B6, Dipen 18:23): no tax lines, no toggle.

**SC-17 (FR-127, FR-128, B1, B5, B8, T1).** `note` holds the 14 FR-127 fields + issuer, FY, `settlement_id`, version. **Issuer** = invoicing entity, else Settings `default_issuer` (B1). **T1:** next `n` per issuer per FY (CN/DN separate); **edit = base + `-Rn`**; vN SUPERSEDED; **cancel burns**. `note.status` ISSUED|SUPERSEDED|CANCELLED (D-630); DRAFT dropped. Cancel = new CANCELLED row + burn, not in-place. Settlement immutable; note edit/cancel is note-only. Edit/cancel (G6): `msg_claim` first; `settlement` FOR SHARE; `note FOR UPDATE` + If-Match; `rev=max+1` under the note lock; head = same 2 RTs. PDF (M15) + list/view (M32) (B8) post-COMMIT (F10). FR-128: LKS Delivery outbox, `mentions=[X]`. Events: `settlement.settled`, `note.issued|superseded|void`.

**API (additive):** `POST /v1/trades/{id}/qty-cut` -> 202 `{ask}`; `GET /v1/settlements[/{id}]`; `GET /v1/notes?type&issuer&fy`, `GET /v1/notes/{id}`, `PATCH /v1/notes/{id}` (If-Match, `-Rn`), `POST /v1/notes/{id}/cancel`.

### 2.1 Fence, ask binding, dups (F1, F2, F6, F7)
Fence = the **confirm/answer** claim (WA answer `msg_id` or UI `Idempotency-Key`), not the cut-message claim (already ASKED). **First lock:** `msg_claim FOR UPDATE` + `attempt_id`. Then ADR-017 F8 (ADR-020 §6). `settlement.ask_id NOT NULL UNIQUE` (F2); `cut_msg_id` is data only (nullable on UI). After the **trade** lock: `SELECT 1 FROM settlement WHERE ask_id=$a` (or ask <> OPEN) -> rollback, **200 stored, no new ask** (R2-1). Only then F6 + alloc lock + cuttable qty. F6 mismatch -> rollback, **no number**; own C-2 txn (G1, F8): fence -> `series` (Q) FOR UPDATE -> CAS old ask OPEN->EXPIRED (0 rows -> 2010, no new ask) -> insert. Ask CAS (`OPEN`->`ANSWERED`, 0 rows -> rollback) is **after** series/settlement/note (R2-2). Dups: unique `(settle_dup_key, dup_ord)` always (G9, no VOID); conflict = hold + ask (NFR-25); "distinct" adds `dup_ord` (F7, T5 OK).

### 2.2 State x event (F1; style `03-hld-wa-path.md` §4)
Invariant: at most one settlement and one note number per ask; no number taken until the fence check has passed.
|event|OPEN + claim live|OPEN + claim expired|ANSWERED / DONE|EXPIRED|number?|
|---|---|---|---|---|---|
|first answer|fence; CAS ask; settle+note if amt≠0; 200|take-over first (row below)|200 stored, 0 writes|0 writes|y iff OPEN and amt≠0|
|2nd member (new msg_id)|after trade lock: settlement for `ask_id` exists (or ask not OPEN) -> rollback, **200 stored, no new ask**; only then F6. In-flight 1st waits on trade, then same|same|**200 stored, no new ask**|0 writes|n|
|replay same key|NFR-17: 202/200 first result, no re-run|take-over only if still OPEN|200 stored|0 writes|n (or already once)|
|UI-started cut, group answer|same as first; bind `ask_id`|same as first|200 stored|0 writes|y iff OPEN, amt≠0|
|take-over after lease|CAS attempt+1; old cannot commit; at most one settle|-|if already ANSWERED: 200 stored|0 writes|at most once|
|task_deadline before BEGIN|cancel; ask stays OPEN; 0 writes|-|-|-|n|
|3001 at BEGIN|0 writes; ask OPEN; retry same key|same|-|-|n|
|COMMIT -> 3006 HELD|bridge retry same key; exactly one settlement/note|-|200 stored|-|once|
|crash after claim, before COMMIT|sweeper/take-over re-runs; one settle|-|stored|-|once|
|ask expiry|ask -> EXPIRED; 0 settle|-|-|later answer ignored|n|
|claim FAILED|0 settle; ask stays OPEN; 0 writes|-|-|-|n|
|task_deadline after BEGIN, before COMMIT|rollback; no number; ask stays OPEN|-|-|-|n|
|lock_timeout|rollback; 503 BUSY; no number; same-key retry|-|-|-|n|
|F6 mismatch (version or cuttable qty)|rollback; C-2 (G1): fence -> series(Q) -> CAS old OPEN->EXPIRED (0 -> 2010); new ask; no number|-|-|-|n|
|C-2 CAS fail (2010)|no new ask; 0 writes|-|-|-|n|
|settle_dup_key conflict|rollback; hold + ask (NFR-25); no number|-|-|-|n|
Model-check (F1, F9, G1, G2): table + broken variants (no ask CAS / app counter / C-2 leaves old OPEN / ask before series) + 2nd answer after COMMIT (R2-1). Owner: U3.23 (G7).

### 2.3 Head-hold budget (F3, F5; p99, warm, VPS at G-VPS limits)
COMMIT wait ~50 ms leaves ~10 ms under `ledger_head`. Per-step p99 ms: pool 10; fence 2; trade + already-settled (R2-1) + F6 1; alloc + qty-down (<= 32) 10; series upsert+lock 2; settlement+note+note_number 3; ask ANSWERED 1; **claim DONE 1 (before head)**. Under head, **2 RTs** (C-1, in the 3-RT / 5 ms cap): RT1 `ledger_head` FOR UPDATE returning `prev_hash`; app chains hashes (< 1 ms); RT2 one CTE = event INSERT (unnest) + head UPDATE + outbox <= 5; COMMIT wait <= 50. Targets: head hold p99 <= 60, series-row hold p99 <= 75, txn p99 <= 150 excl. queue. **Max under `ledger_head` = 3 RTs** (this path uses 2). `lock_timeout` 1 s/statement (head wait 2 s), pool acquire 1 s; timeout -> rollback (no number) -> 503 `BUSY`, same-key retry (F5).

### 2.4 Work outside the txn (F10)
Parse/intent finishes before BEGIN. `price()` / calc are pure in a sync scope. PDF, LKS post, DO `-Rn` / re-allot (F14) are post-COMMIT outbox jobs. No AI, PDF, network or blob write in the settle txn. `toolaah-notes` is on the CI lint that bans awaits on non-DB I/O inside txn scope.

### 2.5 Series / FY (F8)
`UNIQUE NULLS NOT DISTINCT (issuer_id, kind, fy)` (G3). `INSERT .. ON CONFLICT DO NOTHING` then `SELECT .. FOR UPDATE`. FY = `(now() AT TIME ZONE 'Asia/Kolkata')::date` (R2-4). Plain SELECT of the seed (no lock) **before** series upsert (G5); lock `setting` later only if it writes. Else first note of a FY is 1.

```mermaid
sequenceDiagram
  participant G as WA group
  participant F as wa-flow M24
  participant N as notes M38
  participant D as core txn
  G->>F: free-text cut (or UI POST qty-cut)
  F->>N: open ask settle_prem (trade.version, qty, sqoff, X)
  N->>D: ask row only
  D-->>G: confirm parse + ask buyback prem
  G->>F: answer (any member)
  F->>N: confirm(ask, prem, claim)
  N->>D: fence first then one txn
  D-->>G: LKS Delivery post + PDF outbox, @X
```

## 3 Module and waves
M38 `toolaah-notes` (ports/types only; wiring M02,M04,M05,M07,M09,M14,M15,M20,M21,M22). W1 units 0. DAG: Domain 3. U2.29 routes `settle_prem` answers **only** to M38 confirm — M20 must not mark that ask ANSWERED (F12). Queue behind W1.

**M18 `cut_fence` (U2.30; G10/G2).** Handover / extra-short is not read-only. One statement, F8 order: `trade FOR SHARE` -> `allocation FOR UPDATE ORDER BY id` -> recheck `trade.version` + `delivered_peti`. In-flight settle = wait on the trade lock (no flag). SHARE vs settle FOR UPDATE: both take trade first, no cycle; handover waits <= settle p99 150 ms. Below `delivered_peti` -> 2005 `RELEASED_LOCKED`.
|unit|owner|content|FR|
|---|---|---|---|
|U2.37|W2 integrator (was U2.00; that id owns `waves/W2/**`)|after W1 closes: `mod` + empty stubs in M09,M10,M12,M15,M16,M18,M20,M23,M24,M32; no W1 `lib.rs` during W1|T4|
|U2.25|M38|pure `calc`: settle math, sign, half-up rupee, goldens incl. CN .50 (F13)|126|
|U2.26|M38|`NoteService`: series, `-Rn` edit, cancel-burn, immutable settlement|127|
|U2.27|M38|`SettleService`: ask, confirm txn (F1-F8), events, outbox @mention|126-128|
|U2.28|M25|notes/settlement/qty-cut routes|127|
|U2.29|M24|route `qty_cut`; resume `settle_prem` **only** via M38 (F12)|126,128|
|U2.30|M09+M18|`cut_qty`, `is_due`, empty-date hold (B9), set-based qty-down; M18 `cut_fence` (trade FOR SHARE, alloc FOR UPDATE, recheck version)|124,126|
|U2.31|M10|`peti_count` silver only; recompute after cut; gold: no peti|125|
|U2.32|M12|FUTURE gate + partial index (F16)|124|
|U2.33|M16+M20|no pack-list part; no pack-list ask|124|
|U2.34|M23+M30|free-text `qty_cut` intent + golden; no fixed words (B3)|126|
|U2.35|M15|minimal typst CN/DN PDF (post-COMMIT)|127,B8|
|U2.36|M32|notes list/view screen (B8)|127|
|U3.22|M36|e2e SC-15/16/17, hidden tests FR-124..128|124-128|
|U3.23|M38|Sole model-check owner (G7; not U2.19; `ops/model-check-notes/**`; stateright 0.31.0, vendored `Cargo.lock`). Cases: §2.2 + C-2 + G1/G2 (handover-vs-cut). **Broken variants** (app counter / no ask CAS / C-2 leaves old OPEN / ask before series) must fail; attach both outputs.|127; NFR-16|
|U3.24|M35|F3 bench at G-VPS limits + G7 conditions below (F3, F9)|-|
W2 +13 units (U2.37 + U2.25-36) -> **36 active** (U2.23 still held). W3 +3 (U3.22-24). Issues 175+16 = **191** (T6). Ids: LLD layout.

**G7 (plus C1-C6 / G-VPS):** U3.24 at gate limits (RTT p99 40, fsync p99 10, direct): head hold p99 <= 60, txn p99 <= 150, series hold p99 <= 75, 32-reversal worst case; F17 burst (20 saves + 1 re-allot + 2 settles) UI save p99 <= 500. >= 10 interleaved reps, `latency_gate.py`. Outage: BEGIN -> 3001, 0 writes; in-flight COMMIT -> 3006 HELD, retry yields exactly one settlement/note. U3.23 + model-check outputs attached (incl. G1, G2).

## 4 Coverage (no new NFR; 21/21 stays)
FR-124: M09,M12,M16,M20. FR-125: M10. FR-126: M38,M09,M18,M23,M24. FR-127: M38,M15,M25,M32. FR-128: M38,M21,M22. NFR 2, 5, 16, 17, 18, 25 in `03-hld-nfr.md`.

## 5 Remaining opens
**Business (Hanuman / Dipen):** (1) WA words later in Settings (B3, non-blocking). (2) Buy-side cut formula (PRD example is a sale). (3) Several sq-off fills in one cut (v1: one rate). B6 closed: no GST/TDS.
**Technical:** T2 Indrajit re-review of D4 (G10). G1-G10 HLD-drift closed. LLD still open: G11-G14. B6 stays: no GST/TDS.

## 6 LLD items (Nila)
LLD `05-delta-v027-*` filed; HLD aligned (G10). LLD open: G11 note-chain fork, G12 SHARE upgrade, G13 index selectivity, G14 CANCELLED-insert wording. **CR-028:** U2.37 owns `0201_do_number.sql`; W1 M16 unchanged; DO `-Rn` consumer unassigned (Lakshmana tracks, G8).

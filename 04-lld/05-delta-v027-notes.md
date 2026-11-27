# LLD delta v0.27: M38 toolaah-notes — API, data, errors (G4) v0.1, 27-11-26
Nila. Sources: `03-hld-delta-v027.md` v0.3 §1-6 (PASS 18:37), ADR-020 D3, ADR-017 F8 amended, ADR-016 :13 (CR-028), FR-124..129, `_reviews/indrajit-g3-delta-v027.md` §Closeout. Additive only (T4, CR-027 `contracts-v1.1`). Does not edit W0/W1 LLD files or any 03-hld*/decisions/ADR/gates.md. Sister files: `05-delta-v027-txn.md`, `-layout.md`, `-budgets.md`.

## 1 M38 crate and wiring
`crates/toolaah-notes/` (own `lib.rs` only). Ports: `Calc`, `NoteService`, `SettleService`. Wiring allowed: M02, M04, M05, M07, M09, M14, M15, M20, M21, M22. **M38 must not call M08** (B6 / FR-129): no `toolaah-tax` dep, no `Tax` port, CI lint bans `toolaah_tax` in this crate. Calc is pure, sync scope, i64 paise + qty 1e-4 + i128 intermediate, no floats (ADR-020 §7). On `hot-paths.toml` and the txn-scope no-await lint (F10).

## 2 APIs (additive; `contracts/openapi/paths/notes.yaml`, `$ref` from `core-v1.yaml` by M00 CR-027)
|method|path|in|out|
|---|---|---|---|
|POST|`/v1/trades/{id}/qty-cut`|`{qty, sqoff_mcx_paise}` + `Idempotency-Key`; If-Match optional|202 `{ask}` (same group confirm). 0 business writes (FR-5)|
|GET|`/v1/settlements`, `/v1/settlements/{id}`|query / id|200 settlement (immutable)|
|GET|`/v1/notes`|`type`, `issuer`, `fy`|200 list|
|GET|`/v1/notes/{id}`|id|200 note, 14 FR-127 fields|
|PATCH|`/v1/notes/{id}`|If-Match required; body reason?|200 `-Rn` (vN SUPERSEDED, read-only)|
|POST|`/v1/notes/{id}/cancel`|If-Match|200; burns `n` (all revs), never reused|

WA: free-text `qty_cut` intent (no fixed words, B3); M24 opens ask `settle_prem` (Q-nnn) via M38; answer (any member) goes **only** to M38 confirm (F12). UI cut uses the same ask + group confirm. Payload: trade id, `trade.version` (F6), qty, sq-off MCX, cut msg id (data; null if UI), sender X.

## 3 Money and B6
`diff/kg = sell_net - buyback_net` (each = MCX + prem, M07). `amount = qty x diff` in i128. Round **|amount| half-up to the nearest rupee, then apply the sign** (B4, F13). Golden: 35 x (153752-152739) = 35,455 DN; plus a CN .50-paise case (U2.25). diff > 0 -> DN (party pays); < 0 -> CN (we pay); **diff = 0: settlement row, no note, no number, log only**. **No GST / no TDS** on CN/DN (B6, Dipen 18:23, FR-129): plain `amount_rupee` only; no tax lines, no tax snapshot, no toggle. Status is not used for money. **B6 CLOSED (Lakshmana 18:49, decision D-630):** `note.status` = `ISSUED | SUPERSEDED | CANCELLED`, NOT NULL, CHECK `status IN ('ISSUED','SUPERSEDED','CANCELLED')`. **DRAFT is dropped everywhere.** Every **issue** path inserts **ISSUED** (settle confirm, `-Rn` edit). **ISSUED->SUPERSEDED** is the only update of an ISSUED row, status-only (and it **bumps `version`**, G11), and it runs **before** the successor INSERT (G11-R). No money/field edits after ISSUED. **G11-C cancel:** UPDATE vN -> SUPERSEDED (+version) FIRST, then INSERT a CANCELLED reversal with `supersedes_note_id=vN` (same `settlement_id`; takes no `note_number`), plus BURN + event `note.void` -- not an in-place flag. A 2nd cancel or edit-after-cancel on that vN fails the ISSUED recheck (2001). **BURN** (D-630 unchanged): existing `note_number` rows for that `n` (all revs) are set `state=BURNED` and never reused; the CANCELLED row does not take a number. Why: append-only like `-Rn` and C-2 (next state is a new row; the ISSUED document is not rewritten into a still-mutable object).

## 4 Numbering — B1 CLOSED (D-631, Lakshmana 19:57)
Schema and lock/next-n are built (ADR-020 §1-2). **B1 CLOSED (D-631, Lakshmana 19:57, relayed Hanuman):** CN/DN issuer = the issuer (GST company) of the original booking/invoice being settled; no invoice yet (future sale) -> Settings `default_issuer`. `resolve_issuer(trade, settings) -> IssuerId` implements this rule (U2.26); series upsert takes that `issuer_id`. Tests use the real rule (no fixture issuer): seed a booking/invoice issuer, or Settings default for a future sale. Separate CN and DN series per issuer per FY (matches `UNIQUE NULLS NOT DISTINCT (issuer_id, kind, fy)`); a burned `n` is never reused (BURN). FY clock (R2-4, G15): `today_ist` from Clock, not DB `now()` (U3.23 fake clock drives 31-Mar/1-Apr); FY label = existing `series.fy` convention; U3.23 covers 31-Mar/1-Apr IST. `INSERT .. ON CONFLICT DO NOTHING` then `SELECT .. FOR UPDATE`. Seed from Settings in the same txn; else first note of a FY is 1. Display: `rev=0` -> `n`; `rev=k` -> `n-Rk`. Edit keeps the base + `-Rn`; cancel burns, never reused.

## 5 `0200_note.sql` (block 0200-0209; new file, M00 merges; never edit W0 SQL)
Additive CHECKs (drop+recreate supersets in this file, no edit of 0001-0119):
- `series.kind` includes `CN|DN` (existing kinds unchanged). Unique `(issuer_id, kind, fy)` is **`UNIQUE NULLS NOT DISTINCT`** (PG16, G3; covers NULL issuer on Q/other kinds; CN/DN always have an issuer, D-631).
- `ask.kind` includes `settle_prem`. `wa_intent` / parse kind includes `qty_cut`. `template.kind` includes `CREDIT_NOTE|DEBIT_NOTE`.
- `settlement`: id, trade_id, **`ask_id NOT NULL UNIQUE`**, `cut_msg_id` nullable (UI cut), qty, sell/buyback net paise, diff_paise_per_kg, **`amount_rupee` plain signed i64 (no tax cols)**, sqoff_mcx_paise, `trade_version`, `settle_dup_key`, `dup_ord` default 0, today_ist date (logged), at. **Immutable** (no UPDATE of money cols). Unique `(settle_dup_key, dup_ord)` always (F7). **No `state` VOID and no WHERE** (G9): settlement is immutable, so there is no VOID writer; a "distinct" answer adds `dup_ord`.
- `note`: 14 FR-127 fields, `status` NOT NULL + CHECK (B6 CLOSED, D-630, §3), issuer_id, fy, settlement_id, version, supersedes_note_id, `reverses_note_id`, `note_number` display, kind CN|DN. Every **issue** path inserts **ISSUED**. **G11-R edit:** UPDATE old vN -> SUPERSEDED (+version) FIRST, then INSERT new ISSUED `-Rn`. **G11-C cancel:** UPDATE vN -> SUPERSEDED FIRST, then INSERT CANCELLED reversal with `supersedes_note_id=vN` (no `note_number`) + BURN existing `n`. Does not uncut the trade or rewrite settlement. G11: under the note lock recheck `status='ISSUED'` (else 2001); `UNIQUE (supersedes_note_id)`; partial `UNIQUE (settlement_id) WHERE status='ISSUED'`.
- `note_number(series_id, n, rev smallint default 0, state ISSUED|BURNED, note_id)`, unique `(series_id, n, rev)`.
- **No new `promised_date` index (G13).** The G4 predicate `side='sell' AND NOT void` plus `promised_date <= $today_ist` matches nearly every historic sale and does not cut the scan. Open/pending state lives on `trade_delivery_v` (`pending = qty - delivered`, status OPEN|PART_DELIVERED|DELIVERED; domain §3), not as a `trade` column, so it cannot go in a `trade` partial index without a new column. M12 (U2.32) query: `trade_delivery_v` with `pending > 0 AND status IN ('OPEN','PART_DELIVERED')` + `side='sell' AND NOT void AND promised_date <= $today_ist`. Planner uses the W0 index `trade(commodity_id, side, price_state) WHERE NOT void` (domain §6). Empty date = HOLD, not in this scan (B9). M12 scan perf: G7 bench, owner U3.24 (5-yr data, per-commodity).
**CR-028** (do not edit W0): `0201_do_number.sql` adds `do_number(series_id, n, rev, state ISSUED|BURNED, doc_version_id)`, unique `(series_id, n, rev)` (T1, same rule as CN/DN). **One owner: U2.37** (schema file; M00 merges). **M16 consumer: U2.38** (Lakshmana 18:54; FR-99 DO `-Rn` edit; depends on U2.37 / `0201_do_number.sql`) (G8).

## 6 Error codes (additive; land via M00 CR-027, not a W2 edit of `errors.toml`)
Reuse: 2001 VERSION_STALE (F6 version / If-Match), 2005 RELEASED_LOCKED (below `delivered_peti` or M18 handover-vs-cut), 2007 SERIES_CONFLICT, 3001 QUORUM_LOST (HTTP 503) at BEGIN, 3004 BUSY (`lock_timeout` / pool), 3006 HELD (in-flight COMMIT). New (next free 2009+):
|num|code|HTTP|when|
|---|---|---|---|
|2009|SETTLE_DUP_HELD|409|23505 on `settle_dup_key`; hold + ask; no number|
|2010|ASK_CAS_FAILED|409|ask CAS 0 rows (confirm OPEN->ANSWERED, or C-2 OPEN->EXPIRED); rollback, no new ask, no number|

21 codes stay until the CR; then 23. Same problem+json model (`00-error-codes.md` §1).

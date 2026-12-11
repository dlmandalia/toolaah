# LLD: error codes 2009-2010, 2014-2030 + 3007 (annex) v0.5, 03-12-26
Nila. **Single source of truth** for codes **2009-2010**, **2014-2030** and **3007**, per Lakshmana ruling, relayed, gates.md **09:05** (2014-2025) and G4-delta v0.53/v0.57 (2026-2030, 3007; 2028 added 18:48, amended 23:27; **2029** is FR-162 parse, HLD v057 v0.6; **2030** is pick refuse). CR-030 codes 2014-2018 were first listed in `08-delta-v042-api.md` §3 (G4 PASS, Indrajit R3; text-only move, that file's G4 PASS content otherwise unchanged). Codes 2019-2025 were first listed in `09-delta-v048-api.md` §2. Codes **2026, 2027, 3007** were first listed in `10-delta-v053-api.md`. **2028** was added 18:48 (CR-034). **2029** `EXTRA_SHORT_SETTLEMENT_INVALID` is the HLD v057 v0.6 proposed parse reject (`11-delta-v057-api.md`). **2030** is the carry/settle pick refuse (`10-delta-v053-txn.md` v0.4). Codes **2009, 2010** were added by CR-043 (first listed in `05-delta-v027-notes.md` §6). 1001-2008, 3001-3006 / 9001 stay in `00-error-codes.md`. Numbers never reused or renumbered (ADR-012). 4xx are not retried by callers; 503 `QUORUM_LOST`/`BUSY` retry rules stay in `00-error-codes.md` §3; **3007** is retryable (same report, never a partial body). NFR-17 replay of a prior success is **200** with the first result, not a new code.

|code|name|HTTP|retryable|meaning|owner unit|source file|
|---|---|---|---|---|---|---|
|2009|SETTLE_DUP_HELD|409|no|23505 on `settle_dup_key`; hold + ask; no number|U2.27 (CR-043)|`05-delta-v027-notes.md`|
|2010|ASK_CAS_FAILED|409|no|ask CAS 0 rows (confirm OPEN->ANSWERED, or C-2 OPEN->EXPIRED); rollback, no new ask, no number|U2.27 (CR-043)|`05-delta-v027-notes.md`|
|2014|BOOKING_POST_STATE|409 (NFR-17 may be 200)|no|CAS lost, action not allowed, or stale `/fail`/`/unknown` (L7); also current-attempt no-op / stale attempt on `query_escalate` (v0.48 reuse)|U2.47 (reuse U2.51)|`08-delta-v042-api.md`|
|2015|BULLION_JID_PINNED|409|no|allowlist removal of `fr60_bullion_jid` while a `booking_post` row is live (T6)|U2.46, U2.47|`08-delta-v042-api.md`|
|2016|CLERK_SEEN_REQUIRED|400|no|mark-sent without `seen_in_group=true` (FR-148/149)|U2.48|`08-delta-v042-api.md`|
|2017|BOOKING_GUARD_TRIPPED|500|no|trigger T1-T7 (`toolaah:<rule>`); app bug, page ops, 0 writes|U2.46, U2.47|`08-delta-v042-api.md`|
|2018|FAIL_NOT_PRESEND|400|no|`/fail` class not in `gowa_presend_class` or not definitive (L5, R3-4); reused for `query_escalate` `/fail`|U2.47 (reuse U2.51)|`08-delta-v042-api.md`|
|2019|INVOICE_STATE|409|no|invoice unique-violation, 0-row CAS, or concurrent first-CURRENT loser (loser stays RECEIVED + FR-156; never 500)|U2.52|`09-delta-v048-api.md`|
|2020|INVOICE_CHECK|400|no|R3-1 CHECK / `is_current` CHECK / invoice transition trigger (`P0001`/`23514`); not an app 409|U2.52|`09-delta-v048-api.md`|
|2021|QUERY_ESCALATE_STATE|409 (NFR-17 may be 200)|no|ask not OPEN (escalate CAS miss); already ESCALATED → NFR-17 200 first result|U2.51|`09-delta-v048-api.md`|
|2022|DEST_JID_PINNED|409|no|FR-60 dest_jid pin (Bullion JID not removable while a `booking_post` is live)|U2.51|`09-delta-v048-api.md`|
|2023|BIND_TOKEN_STALE|409|no|stale or mismatched FR-156 bind token (token must name this exact old/new pair)|U2.52, U2.53|`09-delta-v048-api.md`|
|2024|INVOICE_QUERY_GUARD_TRIPPED|409 or 400|no|other `toolaah:<rule>` P0001 (adjust append, DN pointer, outbox kind, dest_jid bump)|U2.51, U2.52|`09-delta-v048-api.md`|
|2025|MSG_CLAIM_REQUIRED|409|no|WA confirm without a live `msg_claim`|U2.52, U2.53|`09-delta-v048-api.md`|
|2026|PENDING_DELIVERY_PARAM|400|no|any date/from/to/promised_date/range/as_of, or a party id, in **HTTP** query/body/headers (FR-157); 0 query. WA free text / unknown command → help, not this code (m3)|U2.54|`10-delta-v053-api.md`|
|2027|PENDING_DELIVERY_ACTOR|403|no|JID maps to 0 parties and chat is not dest class `lks_group`, or maps to 2+ parties; no data; FR-2 audit|U2.54|`10-delta-v053-api.md`|
|2028|TRADE_CLOSED_SHORT|409|no|delivery or allocation on a trade with `closed_short_at` **already set** (FR-159 settle stamp only; C-053-1). Does **not** apply to FR-56 awaiting or FR-158 carry. 0 writes|U1.41 (CR-034)|`build-start/issues/CR-034-m18-extra-short-closed-short-stamp.md`|
|2029|EXTRA_SHORT_SETTLEMENT_INVALID|400|no|typed or imported Extra/Short Settlement text is not one of the three FR-162 templates (HLD v057 v0.6); 0 event, 0 write|U2.60|`11-delta-v057-api.md`|
|2030|SHORT_PICK_REFUSED|409|no|carry/settle pick when the ask is not OPEN, or view pending=0 (fill-before-pick / first-pick loser). 0 stamp, 0 notes, 0 FR-162 event. Successful-pick replay is NFR-17 200, not this code|U2.56|`10-delta-v053-txn.md`|
|3007|STATEMENT_TIMEOUT|503|yes|`statement_timeout` (~2 s) on the pending-delivery READ ONLY txn, **or** M26 report-semaphore acquire wait > 2 s (M2); never return partial totals; WA retry text; FR-2 audit|U2.54|`10-delta-v053-api.md`|

Reused (not redefined here; see `00-error-codes.md`): `3001 QUORUM_LOST` 503, `3004 BUSY` 503, `3006 HELD` 503, `2001 VERSION_STALE` 409. v0.48 usage: 3001 at BEGIN = 0 writes, retry same key (escalate retry **must** still insert the banner); 3006 on COMMIT = first result on same-key retry (banner present or re-inserted).

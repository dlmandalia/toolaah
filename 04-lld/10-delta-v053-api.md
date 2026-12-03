# LLD W2/W3 delta v0.53: pending-delivery API, actor, errors v0.5, 03-12-26
Nila. Siblings: `10-delta-v053-{data,budgets,layout,txn}.md`. HLD v053 v0.4 + v057 v0.6, PRD v0.58. Codes **2026–2030, 3007**: `00-error-codes-2.md` (SoT). `party_id` is **never** taken from message text or query params.

## 1 `GET /v1/reports/pending-delivery` (M25, U2.54)
Dashboard / staff UI: all parties (M26 omits the party filter). No date or range control. Query string, body, and headers must not carry `date`, `from`, `to`, `promised_date`, `range`, `as_of`, or any `party_id` / `counterparty_id`: if present → **400 2026**, 0 query. (`GET /pending` paged list is unchanged and is not this report.)

200 body (same snapshot): per-party sections; buy and sell as **separate** sections, never netted; each commodity has a working line `booked − LEAST(delivered, booked) = pending` and date rows; **'No date' last** (`g_date=0 AND promised_date IS NULL`, omit when 0); `incomplete` flag when `incomplete_qty > 0`; **`short_awaiting_decision`** flag on FR-56 open-ask rows (carry rows unflagged); then grand totals per side. Qty only (ADR-007). Extra and settled shorts are absent (pending 0).

## 2 WA command grammar (m3) then actor
Accepted tokens only (normalize: trim, collapse whitespace, lowercase, strip a leading `/`). Exact matches, no extra words:
- `pending delivery`
- `pending-delivery`
- `pendingdelivery`
- `pending`
Anything else, including those tokens plus dates or a party name, is **not** a report command: reply with **help text** listing the four tokens (HTTP 200, no query, **not** 400 2026). 2026 applies to **HTTP** date/party params (§1) only, not free-text chatter.

On a matching command, normalize the sender JID to `party_contact.number` (FR-74, M05; unique `(party_id, number)`; number MAY be shared, V14 / ADR-021). Actor + `dest_jid` class are read in the **same RR READ ONLY txn** as the query, **no row locks** (m2):
- exactly one `party_id` → M26 filter `counterparty_id = $party_id` (**even if** the chat is dest class `lks_group` — R11b, own party only)
- zero hits: if `chat_jid` is dest class **`lks_group`**, treat as staff and return **all** parties; otherwise **2027**, no data, FR-2
- two or more `party_id`s → **2027**, no data, FR-2

JID A must not read party B. Enforce the same filter inside M26 (staff/dashboard omit it).

## 3 Timeout + semaphore (n2, M2)
`statement_timeout` 2 s on the read txn. M26 report semaphore **= 2** concurrent; waiter acquire **≤ 2 s**. Either miss: **503 3007**, WA retry text, FR-2, **never a partial totals body**. Client may retry the same report (retryable).

## 4 Write-path codes (txn.md)
**2028** `TRADE_CLOSED_SHORT` 409: delivery or allocation on a trade **already stamped** (FR-159). 0 writes. Does **not** fire on awaiting or FR-158 carry.
**2030** `SHORT_PICK_REFUSED` 409: pick when the ask is not OPEN, or `pending = 0` (fill-before-pick / lost first-pick), or a **different** Idempotency-Key on an already-answered ask. 0 stamp, 0 notes, 0 FR-162 event. **Same** Idempotency-Key / `msg_claim` already DONE → NFR-17 **200** stored (m3), not 2030. Ask CAS 0 rows in the settle/carry txn → ROLLBACK 2030 (M1).
**2029** `EXTRA_SHORT_SETTLEMENT_INVALID` 400 is the FR-162 parse reject (`11-delta-v057-api.md`), not this pick code.

## 5 FR map
|FR / NFR|API / data|unit|
|---|---|---|
|FR-157|this GET + accepted WA commands; all dates; per-party buy/sell; working with LEAST; INCOMPLETE + awaiting flags; 'No date'; rows sum to grand|U2.54, U2.55, U3.31|
|FR-158|carry stays in the report, pending leftover, PART_DELIVERED, no flag, no stamp|U2.54, U2.56, U3.31|
|FR-159 / FR-56|settle stamps and drops out; awaiting flagged until pick; ask to LKS Delivery|U2.54, U2.56, U3.31|
|FR-127|CN/DN on settle, same short kg as the stamp|U2.57|
|FR-55|extra pending 0, not a row, not −pending|U2.54, U3.31|
|FR-17|GREATEST clamp; non-extra `delivered+pending+short_closed_qty=qty`|U2.54, U3.31|
|FR-68 / FR-7|INCOMPLETE included; `incomplete_qty=SUM(pending)` (m1)|U2.54, U2.55|
|FR-74|JID → `party_contact`|U2.54|
|FR-2|audit on 2027, 3007, 2028, 2030|U2.54, U2.56|
|NFR-2|p95 <= 1 s or ADR; semaphore 2 must not break write-path gates|U3.31|
|ADR-004 / 007 / 021|no stored status; no cross-unit add; V14 multi-party JID refused|U2.54, U2.55|

## 6 Render (M32 dashboard, M22 WA body — U2.55)
Per-party sections; buy and sell apart; working line with LEAST; INCOMPLETE flag; **awaiting flag**; 'No date' last; dashboard all parties; WA uses the filtered snapshot; **no date control** in UI. Help text is M22, not a 400. Carry looks like ordinary pending (no extra badge).

# LLD W2/W3 delta v0.53: pending-delivery API, actor, errors v0.2, 03-12-26
Nila. Siblings: `10-delta-v053-{data,budgets,layout}.md`. Sources + rulings: data.md (18:41 CR-034 / M2). Codes **2026, 2027, 3007**: `00-error-codes-2.md` (SoT). `party_id` is **never** taken from message text or query params.

## 1 `GET /v1/reports/pending-delivery` (M25, U2.54)
Dashboard / staff UI: all parties (M26 omits the party filter). No date or range control. Query string, body, and headers must not carry `date`, `from`, `to`, `promised_date`, `range`, `as_of`, or any `party_id` / `counterparty_id`: if present → **400 2026**, 0 query. (`GET /pending` paged list is unchanged and is not this report.)

200 body (same snapshot): per-party sections; buy and sell as **separate** sections, never netted; each commodity has a working line `booked − delivered = pending` and date rows; **'No date' last** (`g_date=0 AND promised_date IS NULL`, omit when 0); `incomplete` flag when `incomplete_qty > 0`; then grand totals per side. Qty only (ADR-007).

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

## 4 FR map
|FR / NFR|API / data|unit|
|---|---|---|
|FR-157|this GET + accepted WA commands; all dates; per-party buy/sell; working; INCOMPLETE flagged; 'No date'; rows sum to grand; no date filter|U2.54, U2.55, U3.31|
|FR-56|view `closed_short` / `short_closed_qty`; excluded from the report; CR-034 stamp|U2.54, U1.41, U3.31|
|FR-17|`delivered + pending + short_closed_qty = qty` on all view rows|U2.54, U3.31|
|FR-68 / FR-7|INCOMPLETE included; `incomplete_qty = SUM(pending)` on those rows (m1)|U2.54, U2.55|
|FR-74|JID → `party_contact`|U2.54|
|FR-2|audit on 2027 and 3007|U2.54|
|NFR-2|p95 <= 1 s or ADR; semaphore 2 must not break write-path gates (budgets §3)|U3.31|
|ADR-004|no stored status / pending column|U2.54|
|ADR-007|no cross-commodity / cross-unit add|U2.55|
|ADR-021 V14|shared number not merged; multi-party JID refused|U2.54|

## 5 Render (M32 dashboard, M22 WA body — U2.55)
Per-party sections; buy and sell apart; working line; INCOMPLETE flag; 'No date' last; dashboard all parties; WA uses the filtered snapshot; **no date control** in UI. Same grouping as data.md §3 (n1). Help text is M22, not a 400.

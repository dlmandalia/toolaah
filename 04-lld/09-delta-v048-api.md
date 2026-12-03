# LLD W2/W3 delta v0.48: invoice + query_escalate API, errors, FR map v0.3, 29-11-26
Nila. Siblings: `09-delta-v048-{data,txn,table,budgets,layout}.md`. Sources + rulings: see data.md. Indrajit G4 R1 M1–M10; G4 R2-1..R2-3. PRD on disk **v0.52**. Actor (Q9, phase 1, no logins): declared UI user name + device id, or WA sender JID; audited; **not** a free-text unauthenticated field (FR-2).

## 1 Endpoints (M25 `toolaah-api`; U2.53 wires)
|method|body|result / codes|
|---|---|---|
|`POST /v1/invoices` (ingest)|`{issuer_id, invoice_no, fy?, document_date?, party_id?, booking_id?, do_id?, payload}`|201 `{id, status:'RECEIVED'}`. fy from Clock if omitted (doc date else `today_ist`), frozen. Dup `(issuer,no,fy)` → **409 2019**. No CAS. Notify LKS group only, no supplier|
|`POST /v1/invoices/{id}/current` (first-CURRENT)|`{expected_version, actor}`|200 `{id, status:'CURRENT', chain_root_id=id}`. Unique-violation on live key → **409 2019**, loser stays RECEIVED + FR-156 prompt. Neither-key / null party is **DB CHECK** (R3-1), mapped **400 2020**, not an app 409|
|`POST /v1/invoices/{new}/bind-prompt` (FR-156)|`{old_invoice_id}`|201 `{token, prompt:'Inv N replaces M?'}`. Locks new **FOR SHARE**, no CAS. INSERT `invoice_bind_prompt` (`UNIQUE(old,new)`); stale/dup → 200 with same token (NFR-17) (M6)|
|`POST /v1/invoices/confirm` (UI confirm)|`{old_invoice_id, new_invoice_id, bind_token, expected_versions, actor}`|200 `{old:'SUPERSEDED', new:'CURRENT', adjust_id?}`. After both invoice locks, check the FR-156 token **before any CAS**; mismatch/stale → **409 2023, 0 CAS** (R2-3). 0-row CAS → **409 2019**. `dup_key=(old,new)` → NFR-17 first result. No auto-bind|
|`POST /v1/wa/invoices/confirm` (WA confirm)|same + `{msg_claim_id}`|same. Starts at `msg_claim FOR UPDATE` (txn §3). Missing claim → **409 2025**|
|`POST /v1/asks/{id}/escalate` (UI or WA tap)|`{actor}` (`id` = `ask.id` = idem key)|200 `{ask:'ESCALATED', banner_id, outbox_id}`. CAS OPEN→ESCALATED. Banner **required** in the same txn (unique on `ask_id`). Already ESCALATED → NFR-17 200 first result. Missing banner insert rolls back. **No** `POST …/resend` for this kind|
|`GET /v1/banners`|cursor|200 `{items}`; escalate banners included (FR-151 guaranteed channel)|
|`PUT /v1/dest-jid/{jid}`|`{class:'lks_group'\|'dipen_admin', expected_version, actor}`|200 `{allowlist_version: n+1}` (INSERT starts at **1**, M7). Empty class delete → 200; FR-60 pin → **409 2022**. Handoff (NEW→CLAIMED) stamps this version, **not** `gate_version` (M3)|
|`POST /v1/wa/outbox/{id}/ack` (kind=`query_escalate`)|as v0.42|{ask_id, state:'DONE'}. Late after UNKNOWN → DONE, **does not send**. Unlinked id → 200 `{posted:false}` (no auto-send). Stale attempt → **2014 / NFR-17 200**|
|`POST /v1/wa/outbox/{id}/fail`|`{reason, class, definitive:true, attempt_no}`|auto-retry path only (max 3, then HELD). Never clerk. Class must be in migration-seeded, non-editable **`gowa_presend_class`** (v0.42 L5; no INSERT/UPDATE/DELETE for `toolaah_app`; no second list) and `definitive=true`, else **400 2018** and the bridge reports `/unknown`. GOWA 4xx alone is never fail. Until G5 fills the table, only `local_log` is seeded (FR-151 auto-retry dormant except that class; tell Dipen at the G5 demo) (M4). Kind rule: no DEAD|
|`POST /v1/wa/outbox/{id}/unknown`|`{reason, phase, attempt_no}`|200; expiry txn (txn §5). Terminal UNKNOWN. Stale attempt → 2014 / NFR-17 200|

FR-150 **group** queries enqueue dest class `lks_group` only (0 private msgs to Dipen). Only `query_escalate` may target `dipen_admin`. Both escalate enqueue paths go through **M21**, never a direct GOWA call.

## 2 Error codes (additive)
Codes **2014-2025**: `00-error-codes-2.md` (single source of truth, per Lakshmana ruling, relayed, gates.md **09:05**). 2014-2018 reused from CR-030; 2019-2025 added here (names and retryable flags live only in the annex). 3001/3004/3006 reused from `00-error-codes.md`: 3001 at BEGIN = 0 writes, retry same key (escalate retry **must** still insert the banner); 3004 = lock_timeout (stmt 1 s typical, `ledger_head` 2 s, pool 1 s); 3006 on COMMIT = first result on same-key retry (banner already present or re-inserted).

## 3 FR map (disk PRD v0.52)
|FR|API / data|txn / table|
|---|---|---|
|FR-150|group query enqueue `lks_group` only; `ask` row per query; `id=ask.id`|txn escalate uses this id as idem key|
|FR-151|`POST …/escalate`; banner required; WA via outbox `query_escalate`; auto-retry max 3 then HELD/UNKNOWN; **no clerk resend** (gates.md 08:50)|txn §4, table §2|
|FR-152|ingest RECEIVED; first-CURRENT; confirm old CURRENT→SUPERSEDED then new RECEIVED→CURRENT|txn §2-3|
|FR-153|DN ISSUED→ADJUSTED only; pointer immutable; identify by stored ref, not "all DNs on the booking"|data T5/T5b|
|FR-154|posted ledger/sheet/settlement/DN amounts never rewritten; `invoice_adjust` append-only `UNIQUE(old,new)`|data T4|
|FR-155|no confirm → 0 supersede (02-prd-invoice.md v0.52); FR-156 prompt alone does not bind|txn §6; table §5.8; e2e U3.29|
|FR-156|bind-prompt token; `Inv N replaces M?`; confirm requires the token; no auto-bind; prompt path **no CAS**|txn §6|
|FR-2|every dest_jid write + escalate CAS records actor (declared user+device or WA JID)|api §1|
|FR-60|dest_jid T6 pin|data T6|

Notify-LKS (no supplier) is a confirm **side condition**, not FR-155 (M8). Money never on the ADJUST event itself (delta is on `invoice_adjust` only). **`delta_paise` = new invoice net − old invoice net**, net-rate unit, signed paise (e.g. ₹1,53,452.00 → ₹1,53,414.88 ⇒ −3712); asserted by Sushena AT-FR-154-a (per Lakshmana, relayed, 18:31). Sheet-mirror outbox: txn §3.

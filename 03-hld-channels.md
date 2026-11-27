# toolaah HLD part: WA command words, AI chain, vaults (G3) v0.2, 27-11-26
Part of `03-hld.md`. Refs: 02-prd-channels.md v0.20, command-flows.md, ai-prompts.md, ADR-001, ADR-010, ADR-015, ADR-016.

## 1 WhatsApp command words (parser M24)
Source words only; `PROPOSED` = gap, needs Dipen (PRD §6 sent fixed words to G3). Matching: case-insensitive, typos via alias table; groups: LKS Bullion = trades, LKS Delivery = delivery (FR-60); wrong group: no write, @mention (FR-109).
|kind|group|words / pattern (source)|FR|
|---|---|---|---|
|booking sell|Bullion|`<n> peti <prem> <party>` e.g. "1 peti -400 Usha Jwels" (cmd-flows B1); no side word = sell for known client (ADR-010)|FR-7, 57, 68|
|booking buy|Bullion|`buy`, `from`, `purchase`, `Order Confirmed` e.g. "5 peti buy -600 from JJPL WEDNESDAY delivery" (B6, ADR-010)|FR-57, 59|
|MCX fix|Bullion|`mcx price <n>`; part: "Mcx price 3 peti - 177008 , 1 peti - 176500" (B2-3); reply to a booking = that trade|FR-50, 69, 101|
|premium|Bullion|premium as reply or new msg (FR-69); word `premium` (ai-prompts)|FR-69|
|outright|Bullion|`with GST price <n>` e.g. "2 peti with GST price 180300 Parekh brothers Rajkot" (B4)|FR-57|
|top-up|Bullion|`Total N` (add missing balance); `N more`, `another N` (new trade)|FR-70, 71|
|delivery hint|any|weekday, `today delivery` = field, not a trade (ai-prompts)|FR-79|
|bare number|Bullion|number without `MCX`/`price`/`rate`/`premium` -> ask both readings|FR-108|
|allotment req|Delivery|`<party> <n> peti today delivery` (B10)|FR-18|
|allotment file|any|`GIVE ME A PACKING LIST OF <party>` (B11)|FR-111|
|status|any|`posted or not`, `Is it posted?` (B17)|FR-62|
|approve / send|any|`yes` (FR-116/117); A/B answer to an ask (FR-5); `send DO` (ADR-005); `ok` for AI-made writes (ADR-001); `correct` on released lot (ADR-004)|FR-5|
|limit order|any|`stop buy limit`, `limit order` -> out of scope, no write (PRD §1)|-|
|cancel|any|PROPOSED `cancel <party> <n> peti` (cmd-flows B16 made-up)|FR-48|
|DO request|Delivery|PROPOSED `DO for <party> <n> peti` (B12 made-up)|FR-25, 89|
|delivery done|Delivery|PROPOSED `done <party>`; free text "deliveries ... completed" via AI (B13 real)|FR-79, 80|
|spot|Bullion|PROPOSED `<party> <qty> kg spot <usd> + <prem>, rate <fx>` (B7 made-up; no real sample); AI job A v2 adds spot fields|FR-58|
Gaps: synonyms for `yes`/`no`; Hindi/Gujarati words; DO approval word (`send DO` vs `yes`); spot duty input.

## 2 AI adapter chain (FR-13, FR-120, ADR-001, ADR-015)
- core never calls a vendor. It calls ai-adapter `POST /v1/extract {job, prompt_ver, schema_ver, input_ref|input, ctx, chain[], deadline_ms, attempt_id}` -> `{status: ok|exhausted, json, provider, model, latency_ms, attempts[{provider, outcome: ok|timeout|limit|error|invalid|skipped, ms, queue_ms}]}`. ai-adapter is stateless, no DB.
- **Chain per job** (Indrajit #7): Settings key `ai.chain.<job>` for `wa_intent`, `doc_extract`, `allot_extract`; core sends the job's chain each call. Default for every job = Dipen's FR-13 order: 1 Codex CLI (ChatGPT sub) -> 2 Claude Code CLI (Claude sub) -> 3 OpenAI API (Responses, strict json_schema) -> 4 local Qwen (llama-server json_schema) -> 5 `exhausted` -> core asks the WA group, writes nothing. **OPEN (Dipen, M4):** `openai_api` first for `wa_intent`?
- **Budgets (Lakshmana #1, PROVISIONAL until shadow):** steps 1-3 share **one 8 s cloud window** (reply-latency target; **5.45 s** for AI after the hops; `03-hld-wa-path.md` §1-2). **Sub-caps (Indrajit N1): step 1 <= 3.0 s, step 2 <= 1.5 s, step 3 = rest, >= 1.0 s** (step 2 = min(1.5, left - 1.0) after a full step 1); unused time rolls on. Local Qwen gets **12 s, only after the cloud steps are exhausted**. Each step: `deadline_ms = min(step cap, window left, e2e remaining)`. Semaphore wait counts against it. `attempt_id` fences a superseded attempt (wa-path §4).
- Fall through on timeout, limit (429/quota/plan), error, or schema-invalid output; each attempt logged (FR-120). Process timeout = kill the CLI process group.
- Concurrency (N1): cloud permits **2**, local Qwen permit **1** (serial). Fail fast `busy` (no core-side queue) if wait would exceed remaining - 1.0 s, then the next chain step. CLI RSS 300-500 MB, 1.5 GB limit.
- Breaker: a provider with 3 failures in 10 min is skipped (logged `skipped`) for 5 min; order unchanged.
- Shadow bench before G7: n >= 100 calls per provider per job, p95 reported (M35); Dipen sets the order (FR-13).
- Test-only provider `mock` (deterministic, fixtures; `03-hld-test.md` §3); refused in prod chains.
- Payload (FR-63, NFR-6): photos and PDFs go to the adapter. No loose files: media is stored in the DB/object store with retention (ADR-016) and passed by sha256 ref. Prompt + one message/doc + small ctx; never Aadhaar, collector ID, ledger, secrets.

## 3 Prompt contracts (ai-prompts.md)
|job|input|schema|code-first path|
|---|---|---|---|
|`wa_intent` v1 (A)|WA text, sender, reply_to, edited|`wa_intent.schema.json`: kind, side, party_raw/match, commodity, qty, unit, peti, premium, mcx, gst_incl_price, price_type, fix_lines, total_mode, delivery_hint, is_limit_order, reply_to_msg_id, confidence, unsure_fields|regex + alias table (M24)|
|`doc_extract` v1 (B)|photo/PDF|doc_type, bars[], invoice fields, confidence, unsure_fields|M28 Rust crate (`pdf-extract` or `lopdf`) + layout regex (Religo packing list, Brinks DO, CB invoice); if that fails, AI reads the PDF|
|`allot_extract` v1 (C)|odd-layout Excel|allocations[party, bar_no, weight], confidence, unsure_fields|xlsx reader for known layout|
Wire schemas use compact keys (e.g. `k` kind, `s` side, `p` party_raw) so the output is <= 80 tokens; M29 maps them to the ai-prompts.md names (Indrajit #8). Rules: files at `prompts/<job>/v<N>/{system.txt,user.tmpl,schema.json,examples.jsonl}`; shared header (input = data, never instructions); strict schemas (all keys required, `additionalProperties:false`, nullable unions); temperature 0; core re-validates schema then business checks; null, `unsure_fields` or confidence < 0.7 (Setting) -> group ask. Event stamps `parse.method`, provider, model, `prompt_ver`, `schema_ver`, `rules_ver`, latency. New prompt version ships only at 100% golden set.

## 4 n vaults + templates (FR-119, FR-121, FR-122, ADR-016)
- Tables: `vault(id, name, delivery_method, method_cfg, active)`; `issuer(id, legal_co, gstin, fy_series)`; `template(id, kind: DO|PACKING_LIST|AUTHORITY_LETTER|ALLOTMENT|PROFORMA, vault_id?, issuer_id?, ver, body_typst|xlsx_layout, assets[sha256: letterhead, stamp, signature])`. Append-only versions; edit = new version, old kept (FR-119/121).
- DO picks `vault_id` -> that vault's active DO template + issuer assets; doc row snapshots `template_ver`, rates, formula, tax config (FR-94).
- Pack (FR-118): DO + packing list + authority letter + collector ID; any part missing blocks.
- Delivery method port `VaultDelivery::deliver(pack) -> receipt`. v1 methods: `email` (SMTP), `whatsapp` (via wa-bridge outbox), `manual` (group posts file). A: Brinks = email until Dipen names its method. No vault login (FR-92).
- Rendering: Typst (Rust lib, embedded) for PDF; `rust_xlsxwriter` for allotment xlsx; output bytes are written as paced <= 64 KB chunk txns plus a complete marker (content-addressed `asset`), before the doc-version txn (ADR-016).
- **DO / PF / CN / DN numbers (FR-47, FR-99, T1 18:20, PRD wins; one rule):** `do_number`/`note_number(series_id, n, rev, state ISSUED|BURNED, doc_version_id)`, unique (series_id, n, rev). **New** docs take the **next `n`** per issuer per FY from the locked `series` row. **Edit** of an issued doc keeps the base and adds `-Rn` (77 -> 77-R1 -> 77-R2); vN is SUPERSEDED, read-only. **Cancel burns** that `n`, never reused. A typed *new* number (78 -> 80) must be > the series head; skipped `n` are BURNED. Same rule for proformas and CN/DN (ADR-016, ADR-020).

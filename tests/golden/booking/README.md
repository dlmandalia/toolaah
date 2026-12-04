# Golden WA booking corpus (U2.21, M36)

Written by the holdout-writer role only (04-lld/02-layout-w2w3.md §1.6, ADR-024).
Builders never edit this tree. The replay runner is U2.22 (`tests/e2e/replay/`).

Source: the snippets in `07-test-plan.md` §3 only, with party names as written there
(ADR-024). The chat export `lks-bullion-chat.txt` is not used.

## Case file
One `gc-<id>.json` per case, in the shape from `04-lld/02-w2-ops.md` §6:
`{id, chat_line, wa_msg_json, expect{writes, asks, reply_re, eyes}}`.

- `wa_msg_json`: a GOWA webhook object (`{event, device_id, payload{id, chat_id, from, from_name, timestamp, is_from_me, body}}`, as `toolaah-gowa-stub/fixtures/inbound_text.json`), or an array of them sent in order. All cases post to the LKS Bullion group `120363000000000000@g.us` (contracts fixtures). A quoted reply sets `payload.replied_to_id` (and `quoted_body`) to an earlier message id of the same case.
- `expect` is checked after the last message. It counts the **whole case**, so the setup messages count too: `writes` = distinct non-ask ledger objects written by the case's messages, `asks` = new group asks, `reply_re` = a regex that one text reply must match (`null`: no text reply unless `asks > 0`), `eyes` = a 👀 was sent.
- Extra keys, which the loader ignores: `fr`, `at_ids`, `source`, `path` (NFR-1 class: `code` or `cloud`), `given` (preconditions), `want` (business values for U3.01), `note`.
- Money and qty in `want` are decimal strings in INR or kg/g, never floats. `"180300/1.03"` marks a value kept at full mid-step precision (FR-45).

## Preconditions (`given`)
- `isolated: true`: the case starts with no trades, asks or claims for its parties (a fresh DB, or a reset between cases). GC-02e, GC-03a and GC-04b need this to be true.
- `clock_from_msg_ts: true`: the fake clock is set to each message's `payload.timestamp` before it is posted. Trade dates (FIFO, GC-04a) and the NFR-25 day key follow the chat.
- Parties come from `seed.toml`. GC-04a also needs the two bars received first (`given.seed_bars`) and an allotment run before its `want` is checked.

## Test ids (for U2.22)
|test id|cases|
|---|---|
|`golden_wa_set_wired_corpus_p_smoke`|corpus loads + GC-01a|
|`AT-FR-7-a`|GC-03a, GC-03b|
|`AT-FR-70-a`|GC-02a, GC-02c, GC-02d, GC-02e (GC-02b is FR-71)|
|`AT-FR-108-a`|GC-01h, GC-01e|
|`AT-FR-13-a`|GC-01b, GC-01c, GC-01e, GC-01i: AI path through ai-adapter `mock` (`tests/ai-fixtures/`), with no vendor call in core|

## AI path and fixture keys
- A message on the AI path (`path: cloud`) is answered by the ai-adapter `mock` from `tests/ai-fixtures/wa_intent/<key>.json`. A missing key means `invalid`, so the mock fails closed.
- The key is `fixture_key` in `toolaah-ai-adapter/src/mock/mod.rs`: lowercase hex sha256 of `job + "\n" + prompt_ver + "\n" + canonical_input`, that is `job\nprompt_ver\ncanonical_input` joined by newlines. Here `job` = `wa_intent`, `prompt_ver` = `p1`, and `canonical_input` = `{"text":<payload.body>}` as compact JSON with keys sorted and non-ASCII not escaped. See `tests/ai-fixtures/README.md`.
- `python3 evidence/U2.21/check_corpus.py` checks the cases, the test ids, a fixture for every cloud-path body, the keys and the schema.

## Text, dates and figures not in the plan
Every value below is not written in `07-test-plan.md` §3. Each is listed with its reason.

Texts and dates:
- GC-01e: the `...` in L115-117 is dropped. The message is `PURCHASE` plus a newline plus `JJPL 1 PETI 150169` (only the plan snippet is used).
- GC-01g: the plan has no text for the L23 wish, so `Good morning` stands in for it (chat, not a deal).
- GC-01i: the 17-line order (L3-19) is cut down to the snippet `AMS 3000 GM @14496.5/GM Buy`, the only text the plan gives.
- GC-02: the opener premiums are made up, since the plan says only "open 6 peti". The openers are `6 peti -100 Usha` (02a), `6 peti -150 Usha` (02b), `6 peti -250 Usha` (02c) and `6 peti -350 Usha` (02d), each with its own premium so no two cases share a body. They are inputs only; no expected price is derived from them, and `want` repeats them only as the opener's own premium. `Total N` / `10 more` quote the opener (`replied_to_id`).
- GC-04a: the plan gives no dates, so L90 is placed on 24-11 and L93 on 25-11, to exercise FIFO by date and avoid an NFR-25 hold. The message text `1 peti <mcx> -200 Usha` is written in the GC-01b word order, since the plan gives only `1 peti -200 @164479 then 163700`.
- GC-04b: L31 and L32 (1@-1000 twice) are merged into one `2 peti -1000 Chintamani`, so the case has no NFR-25 duplicate hold. It is dated 25-11 so L30 does not share NFR-25 keys with GC-01a.
- All cases: the webhook metadata is made up, since the plan gives none: `device_id`, sender numbers, `from_name` `LKS member`, message ids (`GC01A-M1` …) and timestamps on 24-11-2026 and 25-11-2026, minutes apart. The `date` fields in `want` (GC-01a, GC-04a, GC-04b) follow these timestamps.
- GC-01a: `commodity` `silver` is not in the plan row; peti is the silver unit (1 peti = 30 kg).
- `reply_re`: the regexes are written from the plan's ask and reply texts (GC-01e "MCX or final net?", GC-01h "MCX or net", GC-02 "already 6"); the exact wording of the bot's reply is not in the plan.
- `seed.toml`: the party aliases and roles come from `docs/ai-prompts.md` §2, not from the plan.
- The AI fixture outputs (`tests/ai-fixtures/wa_intent/*.json`) restate each message in paise and qty units; `confidence` and `unsure_fields` are not in the plan.

Derived figures (pure arithmetic on plan figures; nothing else is computed):
- GC-01i: TDS `21111` = 43,489,500 − 43,468,389, the two plan figures. The plan does not state it.
- GC-04a: newer trade net `163500` = 163,700 − 200 (the plan gives only the older net 164,279).
- Quantities in kg = peti × 30 (the plan's 1 peti = 30 kg) where the row gives no kg: GC-01d `60`, GC-02 `180` and `300`, GC-03a `210`.
- GC-01i: `tcs_inr` `0` is from plan row 09 ("buy TDS only"), not from row 01i.

Where the plan gives no money, tax, rounding or quantity figure, the value is left out of `expect` and `want` (or set to `null` where the plan says it is null).

## Open questions for the owner (intake.md)
These are not resolved here. Please confirm at review.
1. GC-01f: the plan says "0 trades; pending note", while `03-hld-channels.md` says a limit order writes nothing. The case expects `writes: 0`. If the pending note is meant to be a stored record, please say so.
2. GC-02: the plan says "open 6 peti" with no premium, so the openers use made-up premiums (inputs only; no expected price is derived from them).
3. GC-04b: the plan lists three Chintamani messages (2@-1100, 1@-1000, 1@-1000). The case merges the last two into one message to avoid a duplicate hold. Confirm, or ask for the plan's three messages as written.
4. GC-04a: the two Usha trades are placed on 24-11 and 25-11 so FIFO by date is exercised. The plan gives no dates.
5. GC-01i: the plan gives the value (43,489,500) and the rounded result (43,468,389). The TDS figure 21,111 is their difference and is not stated in the plan.

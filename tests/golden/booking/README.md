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

## Where the plan text was not usable as written
- GC-01e: the `...` in L115-117 is left out. The message is `PURCHASE` plus a newline plus `JJPL 1 PETI 150169`.
- GC-01g: the plan has no text for the L23 wish, so `Good morning` stands in for it.
- GC-01i: the 17-line order is cut down to the snippet `AMS 3000 GM @14496.5/GM Buy`.
- GC-02: the openers (`6 peti <prem> Usha`) are made up, each with its own premium. `Total N` / `10 more` quote the opener.
- GC-04a: L90 and L93 are on 24-11 and 25-11 (FIFO by date, and no NFR-25 hold).
- GC-04b: L31 and L32 (1@-1000 twice) are one `2 peti -1000 Chintamani`, so the case has no NFR-25 duplicate hold. It is dated 25-11 so L30 does not share keys with GC-01a.

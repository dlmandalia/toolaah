# U1.80 defects: docs/ai-prompts.md §4 versus other documents

Found while building job A (`wa_intent`) prompt v1. The ruling (Lakshmana
27-11 21:20, issue #93) makes `docs/ai-prompts.md` (CR-001, PR #227) the source
of truth, so `prompts/job_a/v1/` copies it as written. None of these gaps is
fixed here; they are for the merger and owners to route.

## D1. Compact wire keys and the 80-token output target
- `03-hld-channels.md:44`: "Wire schemas use compact keys (e.g. `k` kind, `s`
  side, `p` party_raw) so the output is <= 80 tokens; M29 maps them to the
  ai-prompts.md names".
- `04-lld/01-budgets-edge.md:18` (row M30): "compact keys so Qwen output <= 80
  tokens, `n_predict=128`".
- `docs/ai-prompts.md` §4 has full key names only and no compact-key table.
  `prompts/job_a/v1/schema.json` uses the full names, as the doc writes them.
  A filled `wa_intent` answer with full keys is well over 80 tokens.
- Owner: M30 / M29 with the HLD owner. Decide whether compact keys are still
  wanted; if so, a CR adds the key table to `docs/ai-prompts.md` and a job A v2.

## D2. Number and confidence shape versus the contract schema
- `contracts/schemas/wa_intent.schema.json`: `qty` is a string i64 at 1e-4;
  `premium`, `mcx`, `gst_incl_price` and `fix_lines[].mcx` are string i64 paise
  with `pattern`; `confidence` is a single number in [0,1]; `kind`,
  `commodity`, `unit`, `price_type` and `total_mode` are free strings;
  `fix_lines` and `is_limit_order` are nullable.
- `docs/ai-prompts.md` §4: these are plain JSON numbers (rupees), `confidence`
  is an object with keys `kind, side, party, qty, premium, mcx`, the string
  fields are closed enums, and `fix_lines` / `is_limit_order` are not nullable.
- Owner: M29 (mapping the AI answer onto the contract type) and M00 (contract
  schema). Not edited here.

## D3. `</input>` inside message text is not escaped
- `user.tmpl` places the input JSON between `<input>` and `</input>`
  (§8 injection guard). JSON encoding does not escape `<` or `/`, so a message
  whose text contains `</input>` would close the data block early.
- The tests here check that each golden case fills to exactly one `<input>`
  and one `</input>`; no golden text contains the tag.
- Owner: M29 loader, which fills the template at runtime (for example, write
  `<` as `<` in the input JSON).

## D4. `net_price` is named in the job A system text but not in the schema
- §4 system text: "A bare number ... set mcx and net_price null". The §4
  `wa_intent` schema has no `net_price` property, and strict schemas forbid
  extra keys, so the model cannot set it.
- `system.txt` copies the doc word for word, so the sentence stays. Owner: the
  `docs/ai-prompts.md` owner (drop the word, or add the field in v2).

# AI mock fixtures (U2.21, M36)

Read by the ai-adapter `mock` provider in the test stack only (03-hld-test.md §3, ADR-019).
Written by the holdout-writer role only (ADR-024).

## Layout
`tests/ai-fixtures/<job>/<key>.json` = `{outcome, json, delay_ms}`. A missing key means `invalid` (the mock fails closed).

## Key
The recipe is `fixture_key` in `toolaah-ai-adapter/src/mock/mod.rs`:
```
key = lowercase hex(sha256(job + "\n" + prompt_ver + "\n" + canonical_input))
```
That is `job\nprompt_ver\ncanonical_input`, with a newline (`\n`, 0x0A) between the parts.
- `job` = `wa_intent` (job A). `prompt_ver` = `p1` (as in `contracts/fixtures/endpoints/postExtract/request.json`).
- `canonical_input` = the `/v1/extract` `input` object, here `{"text": <message body>}`, written as compact JSON with object keys sorted by UTF-8 bytes, UTF-8 and non-ASCII not escaped (`write_canonical` in the same file). Example: `{"text":"Total 10"}`.
- Example: body `1 peti 163700 -200 Usha` gives `94dde480a27bf26f839337c4f072569fb588c3040c7601a18360fbe57d606077`.
- `wa_intent.keys.jsonl` lists each key with its job, prompt_ver and input, so a reader can recompute every name, and the fixtures can be re-keyed if core later sends more fields in `input`.
- `python3 evidence/U2.21/check_corpus.py` recomputes every key and checks it against the file names and the schema.

## Content
- There is one fixture per distinct message body in `tests/golden/booking/`. Code-path messages have one too, so a message that falls to AI never fails closed by accident.
- `json` matches `contracts/schemas/wa_intent.schema.json`: money is a string i64 in paise, qty is a string i64 at 1e-4, and there are no floats. `delay_ms` is 800, run on the fake clock.
- Ambiguous inputs (GC-01e `150169`, GC-01h `149450`) return `mcx: null`, `confidence: 0` and `unsure_fields: ["mcx"]`, so core asks the group and writes nothing (FR-108).

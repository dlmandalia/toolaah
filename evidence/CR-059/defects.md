# CR-059 defects: gaps found while giving the local provider a native loopback Qwen

Base: origin/main 43fc105. CR-059 edits only `ops/qwen/**`, `toolaah-ai-adapter/src/local/**` and
`evidence/CR-059/**`. Each gap below is logged, not fixed.

| # | Gap | What is missing | Owner | Effect here |
|---|---|---|---|---|
| a | site.toml cannot carry the local URL or model | `contracts/schemas/site.schema.json` has `additionalProperties: false` at the top level and in `ai_adapter` (only `url`), and core parses site.toml with `deny_unknown_fields`, so there is no key for the local server's address or model. `toolaah-ai-adapter/src/main.rs` hard-codes `LOCAL_ADDR = "toolaah-qwen:8080"` and `LOCAL_MODEL = "qwen3.5-4b"`. Same gap as CR-054 defects (c) and (d) (`evidence/CR-054/defects.md`). | Follow-up schema CR: add the local address/model keys to the site schema and `deploy/site/**`, and wire `main.rs` to read them (through `local::config_from_toml`'s loopback rules or an equivalent). | The URL lives in `ops/qwen/qwen.toml` instead. The scripts and the ignored live test read it through `local::config_from_toml`. The running adapter binary still dials `toolaah-qwen:8080`, so it does not reach the native server until the follow-up lands. |

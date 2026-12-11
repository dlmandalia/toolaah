# CR-083 defects: Qwen (`local` step) off by default for go-live (ADR-025)

Base: origin/main bc2d3d0. CR-083 edits only `contracts/schemas/settings.schema.json`,
`toolaah-ai-adapter/src/**`, `toolaah-ai-adapter/tests/**`, `crates/toolaah-settings/tests/**` and
`evidence/CR-083/**`. No SQL migration: `grep -rn "ai.chain" contracts/sql` finds no stored seed.

## Found and fixed

| # | Defect | Fix | Check |
|---|---|---|---|
| 1 | The schema `default` of `ai.chain.wa_intent`, `ai.chain.doc_extract` and `ai.chain.allot_extract` ended in `{"provider":"local","cap_ms":null}`, so go-live chains would wait on Qwen. | The three defaults are now `openai:gpt-6-luna` (3000) then `claude:haiku` (null); the top-level `description` says `local` is not in the default and may be added by a Settings change. | `crates/toolaah-settings/tests/settings_store/cr_083.rs` `default_chains_have_no_local_step_and_validate` (failed on the old schema, passes now). |
| 2 | The adapter binary looked up `toolaah-qwen:8080` (`compose_present`) at start-up, before it bound, even when no request would ever use `local`. | `local::LazyLocalStep` (`src/local/lazy.rs`) picks the address with `select_addr` on its first call, in `spawn_blocking`, once per instance. `main.rs` registers it under `local` and only checks a set `TOOLAAH_QWEN_ADDR` at start-up (text only). | `tests/local/lazy.rs` (resolver 0 times without `local`, once for two `local` requests, 0 times with an override); `tests/qwen_absent.rs` (binary serves `/healthz` and returns `exhausted` with Qwen absent); `tests/qwen_addr.rs` unchanged and passing. |

## Known drift left for follow-up

| # | Gap | What is stale | Owner | Effect here |
|---|---|---|---|---|
| a | `contracts/openapi/paths/settings.yaml` | Its defaults and examples (around lines 54 to 60 and 111 to 117) still show the 3-step chain ending in `local`. Outside this job's owned paths. | Follow-up contracts CR. | A chain with `local` is still valid, so the examples are not wrong, but they no longer show the default. |
| b | `toolaah-ui/src/screens/settings/defaultChain.ts` | The UI's fallback default still ends in `local`, so the Settings screen's 404 fallback shows `local` until fixed. Outside the owned paths. | Follow-up UI CR. | UI only; the adapter and settings store are unaffected. |
| c | `evidence/U0.6/check_schemas.py` | Still encodes the old default with `local`. Outside the owned paths. | Follow-up with row (a). | That script will disagree with the schema default until updated. |
| d | `ops/qwen/README.md` | Still says the address is picked "once at start-up". After CR-083 it is picked on the first `local` call, and a chain without `local` never triggers it. `ops/qwen/**` is out of scope. | Follow-up docs CR on `ops/qwen/README.md`. | Docs only. |
| e | ADR-025 | Not yet in `decisions/` (the folder ends at ADR-023). CR-083 and its tests cite it. | Dipen / architecture follow-up. | No code effect. |

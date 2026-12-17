# CR-182 defects

These files still pin the old cloud (or pre-CR-083 cloud + `local`) default, or `minItems: 1`, after the schema default became `[]`. They are outside this CR's owned paths, so none was edited.

| # | Item | Observed | Cause | Owner |
|---|---|---|---|---|
| 1 | `contracts/openapi/paths/settings.yaml` `AiChain` (two blocks, lines 37 and 94) | `minItems: 1`, so `[]` is invalid per the OpenAPI contract while the JSON schema and `SettingsStore::set` accept it | **Contract divergence**: the JSON schema shape changed here; OpenAPI is read-only for this CR | contracts CR must reconcile (`minItems: 0`, empty-chain meaning) |
| 2 | `contracts/openapi/paths/settings.yaml` `AiChain` `default` (lines 54-59, 111-116) | `openai:gpt-6-luna` 3000, `claude:haiku` null, `local` null | Copy of the pre-CR-083 default; not updated for CR-083 or CR-182 | contracts CR (same as row 1) |
| 3 | `toolaah-ui/src/screens/settings/defaultChain.ts` `DEFAULT_AI_CHAIN` | cloud steps plus a `local` step; shown when `getSetting` returns 404, which is now the AI-off state | Copied from the OpenAPI `default` (row 2) | UI (M30 settings screen), after row 1-2 |
| 4 | `toolaah-ui/tests/settings/fixtures.ts` | default chain fixture with `openai:gpt-6-luna` and `local` | Mirrors row 3 | UI tests, with row 3 |
| 5 | `contracts/fixtures/endpoints/{getSetting,patchSetting,postExtract}/*.json` (`getSetting/response.json`, `patchSetting/request.json`, `patchSetting/response.json`, `postExtract/request.json`, `postExtract/response.json`) | example chains with `openai:gpt-6-luna` / `claude:haiku` | Examples of a cloud chain; still valid values, but read as the default | contracts CR (review whether they should show `[]`) |
| 6 | `evidence/U0.6/check_schemas.py` check `settings_ai_chain_default_gpt_6_luna_claude_haiku_local` | `DEFAULT_CHAIN` is cloud + `local`; `expect(s, {k: []}, False, "empty chain")` no longer holds; `python3 -I evidence/U0.6/check_schemas.py` prints `FAIL settings_ai_chain_default_gpt_6_luna_claude_haiku_local: ai.chain.wa_intent default differs` (it already failed there before CR-182) | Already stale since CR-083 (default lost `local`); CR-182 also makes `[]` valid. Not run by `factory/checks.sh` | U0.6 evidence owner |
| 7 | `ops/smoke/ai-chain.sh`, `ops/smoke/ai-chain.ps1` | `DEFAULT_CHAIN` = `openai:gpt-6-luna` 3000, `claude:haiku`, `local` | The smoke sets its own chain and names it the default | ops (smoke scripts: rename to an explicit "on" chain) |
| 8 | Docs `02-prd.md`, `02-prd-channels.md`, `07-test-plan.md`, `gates.md`, `04-lld/` (`00-contracts-api.md`, `00-claim-state.md`, `02-w2-wiring.md`, `03-w3.md`) | describe the cloud chain as the default | Doc drift; read-only here | docs owner |

# CR-182 — W1: Codex cloud and Qwen local ship OFF by default

Issue #907 (D-662, G7 W1). The three `ai.chain.*` defaults in `contracts/schemas/settings.schema.json` were the cloud chain `openai:gpt-6-luna` (3000 ms) then `claude:haiku`. They are now the empty chain `[]`: the job's AI is off and no provider is called.

## Choice: `[]`, not a provider name

Every non-empty chain needs a provider name, and the only name that is neither cloud nor `local` is `mock`, which is test-only and returns answers. An invented name such as `off` would reach the adapter, which rejects it as an unknown provider (`toolaah-ai-adapter/src/chain/mod.rs` `resolve`), so every unparsed text would get `report(VALIDATION)` instead of the no-AI chat close.

`[]` never reaches the adapter. Core's `chain_steps` (`crates/toolaah-core-bin/src/wire/wa_flow.rs`) accepts only 1 to 4 steps, so `SettingsWaIntent::request` returns `Err` and `SettingsFileCodec::request` returns `None`. `inbound_flow::run_ai` then closes the text as chat (200) with no `extract` call, and a file gets `report(VALIDATION)` with no AI. That is the same path a missing setting takes, which is what a fresh install has: `SettingsStore` has no default mechanism, so `get` on a key with no row is `NotFound`.

## Shape change

- `properties["ai.chain.*"].default`: the cloud chain becomes `[]` (all three keys). See `grep.txt`.
- `$defs.ai_chain`: `minItems` 1 becomes 0, and one `anyOf` branch `{ "maxItems": 0 }` is added for the empty array. The four existing branches and `maxItems: 4` are unchanged, so every non-empty chain keeps its old verdict. The description now says "0 to 4 steps; an empty chain means the job's AI is off (no provider call)".
- Top-level `description`: the default is the empty chain (AI off, CR-182 / G7 W1); cloud (`openai:*`, `claude:*`) and `local` steps are only added through a Settings change; `mock` is test-only. References and "Additive only once tagged contracts-v1" are kept.
- `crates/toolaah-settings/src/settings_store/validate.rs`: `is_ai_chain` accepts `[]`; every other rule is unchanged. The error detail now reads "ai.chain value must be 0 to 4 {provider, cap_ms} steps with a null last cap_ms".

Turning AI on stays a Settings change (`PATCH /settings`): cloud chains and chains ending in `local` still validate (`cr_182::cloud_and_local_chains_still_set`, `cr_083::settings_change_adding_local_still_validates`, `cr_083::explicit_cloud_chain_validates`).

## Fallback audit (requirement 9)

Question: does any Rust path in `crates/toolaah-settings`, `toolaah-ai-adapter` or `crates/toolaah-core-bin/src/wire/wa_flow.rs` fall back to `openai:gpt-6-luna` or `claude:haiku` when the setting is missing? Answer: **none**.

```
$ grep -rn "gpt-6-luna\|claude:haiku" crates/toolaah-settings/src
(exit 1)
$ grep -n "gpt-6-luna\|claude:haiku" crates/toolaah-core-bin/src/wire/wa_flow.rs
(exit 1)
$ grep -rln "gpt-6-luna\|claude:haiku" crates/toolaah-core-bin/src
(exit 1)
$ grep -rn "gpt-6-luna\|claude:haiku" toolaah-ai-adapter/src
toolaah-ai-adapter/src/main.rs:5://! The chain runs the `openai:gpt-6-luna`, `claude` and `local` steps (CR-054),
toolaah-ai-adapter/src/main.rs:13://! `openai:gpt-6-luna` step is the Codex CLI on the ChatGPT subscription
toolaah-ai-adapter/src/codex/mod.rs:3://! CR-057 (M29): the `openai:gpt-6-luna` step, run through the Codex CLI
toolaah-ai-adapter/src/claude/mod.rs:3://! U1.77 (M29): the `claude:haiku` provider step, the chain's fallback.
toolaah-ai-adapter/src/claude/mod.rs:46:pub const PROVIDER_NAME: &str = "claude:haiku";
toolaah-ai-adapter/src/claude/mod.rs:188:/// The `claude:haiku` step. Clones share the spare pool; dropping the last
toolaah-ai-adapter/src/claude/mod.rs:403:/// The `claude:haiku` provider as a chain step, with its prompts.
toolaah-ai-adapter/src/openai/mod.rs:2://! U1.76 (M29): the OpenAI provider step, model `gpt-6-luna` (M4 locked).
toolaah-ai-adapter/src/openai/mod.rs:30:pub const PROVIDER_ID: &str = "openai:gpt-6-luna";
toolaah-ai-adapter/src/openai/mod.rs:32:pub const MODEL: &str = "gpt-6-luna";
(exit 0)
```

The adapter hits are doc comments and the provider registration names (the name a chain step must carry to reach that provider). They are not a default chain: the chain comes in each `ExtractRequest`, and `ChainAdapter::resolve` rejects an empty chain ("chain must have 1 to 4 steps") before any provider call. In core, `wa_flow.rs` reads `ai.chain.*` with `self.settings.get(key)` on every call; a missing key is `Err` / `None` with no fallback value. In the settings crate, `SettingsStore::get` returns `NotFound` for a key with no row (`cr_182::fresh_store_has_no_fallback_chain`).

## jsonschema check (acceptance 4)

One-off check with Python `jsonschema` 4.10.3, run from the repo root:

```python
import json
from jsonschema import Draft202012Validator

schema = json.load(open("contracts/schemas/settings.schema.json"))
Draft202012Validator.check_schema(schema)
val = Draft202012Validator(schema)
cases = [
    ("empty chain", [], True),
    ("old cloud chain", [{"provider": "openai:gpt-6-luna", "cap_ms": 3000}, {"provider": "claude:haiku", "cap_ms": None}], True),
    ("local capped last", [{"provider": "local", "cap_ms": 3000}], False),
    ("5 steps", [{"provider": p, "cap_ms": 1} for p in "abcd"] + [{"provider": "e", "cap_ms": None}], False),
]
for name, value, want in cases:
    got = val.is_valid({"ai.chain.wa_intent": value})
    print(f"{'ok  ' if got == want else 'FAIL'} {name}: valid={got} expected={want}")
```

Output:

```
ok   empty chain: valid=True expected=True
ok   old cloud chain: valid=True expected=True
ok   local capped last: valid=False expected=False
ok   5 steps: valid=False expected=False
```

## Files

- `grep.txt`: `grep -n '"default"' -A3 contracts/schemas/settings.schema.json`.
- `test.log`: `cargo test -p toolaah-settings --locked`.
- `defects.md`: read-only places that still pin the old default or `minItems: 1`.

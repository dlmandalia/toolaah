# U2.13 notes (M29 AI chain smoke on the PC)

Files: `ops/smoke/ai-chain.sh`, `ops/smoke/ai-chain.ps1`, `toolaah-ai-adapter/tests/smoke_chain.rs`.

## Adapter URL (ruling 2101 item 2, ADR-014)

The smoke runs on the host, not on the Compose network, so it does not read
`deploy/site/pc/site.toml` (its `http://toolaah-ai-adapter:8080` is for in-network clients).
All three read `[ai_adapter] url` from a config file in the same shape as site.toml:

- the scripts: `--config <file>`, else `ops/smoke/ai-chain.toml` when it exists;
- the Rust test: `ops/smoke/ai-chain.toml` (from `CARGO_MANIFEST_DIR/..`) when it exists;
- otherwise `http://localhost:8080`.

`ops/smoke/ai-chain.toml` is not committed, so the default is the localhost URL. No environment
variable, IP or machine name is read or hard-coded. A missing `--config` file exits 2. All three
print `SKIP U2.13 ai-chain smoke: <reason>` and pass only when `GET <url>/healthz` gives no 200
within 2 s.

## PowerShell 7 (ruling 2101 item 3)

`ai-chain.ps1` first checks `$PSVersionTable.PSVersion.Major -ge 7`. Under Windows PowerShell 5.1
it prints an error to install PowerShell 7 (pwsh) and re-run, then exits 1. There is no 5.1
fallback.

## trace.csv vs LLD: cloud step split

- `trace.csv` rows FR-13 and FR-120 describe three cloud steps:
  `s1 <= 3 s, s2 = min(1.5, left-1.0) s, s3 = rest >= 1 s`.
- `04-lld/02-w2-wiring.md` §5 and `contracts/openapi/paths/extract.yaml` describe two:
  `s1 <= 3 s; s2 is the rest of the window and at least 1 s`. The locked default chain
  (`contracts/schemas/settings.schema.json` `ai.chain.*`) has two cloud steps
  (`openai:gpt-6-luna` cap 3000, `claude:haiku` null), then `local`.
- The smoke follows the LLD and extract.yaml: luna `ms` <= 3050, and haiku may run only when
  `cloud_window_ms - s1 >= 1000`. `trace.csv` is not changed here (out of scope).

## prompt_ver / schema_ver

- Used `prompt_ver` `p1` and `schema_ver` `s1` for all three jobs, taken from the contract example
  `contracts/fixtures/endpoints/postExtract/request.json`.
- `prompts/job_a`, `prompts/job_b` and `prompts/job_c` each hold a `v1` directory, so the merged
  adapter may expect `v1` instead. This could not be checked against a live adapter (see gaps
  below). If the live run gives `422` or `invalid`, the values in both scripts and the test must
  change together.

## Gaps found (for the merger)

Missing images, providers and wiring are listed in `evidence/U2.13/defects.md` (ruling 2101 item 4).

## Test isolation

`smoke_chain.rs` tests share the adapter's permits (cloud 2 / local 1), so parallel tests would
break cases (c), (d) and (e). Each live test holds the loopback port `127.0.0.1:47213` while it
runs; the OS frees it when the process ends, so nextest's per-process parallel runs serialize
without a stale lock. The lock is taken only after `/healthz` answers, so CI skips are unaffected.

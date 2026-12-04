# U2.13 notes (M29 AI chain smoke on the PC)

Files: `ops/smoke/ai-chain.sh`, `ops/smoke/ai-chain.ps1`, `toolaah-ai-adapter/tests/smoke_chain.rs`.
All three take the adapter URL from `deploy/site/pc/site.toml` `[ai_adapter] url` and print
`SKIP U2.13 ai-chain smoke: <reason>` and pass when site.toml is missing or `GET <url>/healthz`
gives no 200 within 2 s.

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

1. **No runnable adapter on the PC.** `toolaah-ai-adapter/src/lib.rs` `run()` is still empty, so
   the binary serves nothing; `http::router` exists but no `main` wires it to the chain, permits
   and providers with a listener (U2.08 / adapter wiring).
2. **No images.** `deploy/compose.yaml` pins `toolaah-ai-adapter` and `toolaah-qwen` to the
   placeholder digest `sha256:0000…0000`, so `docker compose -p toolaah -f deploy/compose.yaml
   --profile primary up -d --wait` cannot start the stack.
3. **Adapter URL not reachable from the host.** `deploy/site/pc/site.toml` `[ai_adapter] url` is
   `http://toolaah-ai-adapter:8080`, a Compose-network name, and `deploy/compose.yaml` publishes no
   port for `toolaah-ai-adapter`. From WSL or Windows the name does not resolve, so the smoke
   prints `SKIP` even with the stack up. Per spec Req 2 this is not worked around here
   (`deploy/` is read-only to U2.13); the deploy owner must publish the adapter to the host
   (for example `127.0.0.1:<port>`) or give the smoke a host-reachable URL.
4. Because of 1-3, the live red run, `linux-U2.13.log`, `windows-U2.13.log`,
   `calls-linux.csv` and `calls-windows.csv` could not be produced in this round.
5. **No PowerShell 7 on the PC.** Only Windows PowerShell 5.1 (`powershell.exe`) is installed;
   `ai-chain.ps1` needs `pwsh` 7 (`-SkipHttpErrorCheck`, `Start-ThreadJob`).

## Test isolation

`smoke_chain.rs` tests share the adapter's permits (cloud 2 / local 1), so parallel tests would
break cases (c), (d) and (e). Each live test holds the loopback port `127.0.0.1:47213` while it
runs; the OS frees it when the process ends, so nextest's per-process parallel runs serialize
without a stale lock. The lock is taken only after `/healthz` answers, so CI skips are unaffected.

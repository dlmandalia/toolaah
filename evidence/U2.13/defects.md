# U2.13 defects (missing providers, images and wiring)

Recorded per ruling 2101 (Lakshmana for Dipen, 04-12 21:01 IST), item 4: when a provider or a
digest-pinned image is missing, record it here and keep the live smoke red; do not stub the chain.
Re-checked in round 3 on `origin/main` 6f25b3f (CR-053 and CR-054 merged) with the adapter built
and started from this worktree on localhost (ruling 0136 item 3). Live runs: `red.log`,
`linux-U2.13.log`, `windows-U2.13.log`, `calls-linux.csv`, `calls-windows.csv`.

Status after round 3: cases (d) cloud `busy` and (f) `fenced` pass for real on Linux and
Windows, and so does the 180 s run-time check. Cases (a), (b), (c) and (e) stay red because of
defects 6-8, which are provider and deploy gaps outside this job's paths.

Round 4 (rebased on `origin/main` 43fc105, adapter from this worktree on `127.0.0.1:6480`): the
same result on both OSes. Per the ruling of Lakshmana for Dipen (05-12 19:50 IST), which amends
spec AC 4-7, each failing check has a `BLOCKED <case>: <attempts>` line at the end of
`linux-U2.13.log` and `windows-U2.13.log`, and its owner is named in defects 6-8 below. Live-PASS
evidence for (a), (b), (c) and (e) is DEFERRED, not waived: it is rerun for real on a quiet host
after defects 6-8 close, and again before G8. No window is loosened, no provider is mocked, and no
assertion in the scripts or `smoke_chain.rs` is weakened.

## 1. No digest-pinned images (U2.14 / U4.01) - open

`deploy/compose.yaml` pins `toolaah-ai-adapter` and `toolaah-qwen` to
`@sha256:0000000000000000000000000000000000000000000000000000000000000000`. That is not a pin
(ADR-008), and no `toolaah-*` image exists on the PC, so
`docker compose -p toolaah -f deploy/compose.yaml --profile primary up` cannot start them.
`deploy/` is not edited here and no digest is invented.

## 2. Adapter port not published on the host loopback (U2.14) - open

`deploy/compose.yaml` publishes no port for `toolaah-ai-adapter`, and `deploy/site/pc/site.toml`
`[ai_adapter] url = "http://toolaah-ai-adapter:8080"` is the in-Compose name. The smoke reads its
own host URL (`--config <file>` or `ops/smoke/ai-chain.toml`, default `http://localhost:8080`),
so it works against Compose once the adapter is published on a host loopback port.

## 3. No provider implements `ChainProvider` - closed by CR-054

`OpenAiChainStep`, `ClaudeChainStep` and `LocalChainStep` now implement it, and `main.rs`
registers `openai:gpt-6-luna`, `claude:haiku` and `local`. Live calls no longer give 422.

## 4. Permits and the attempt_id fence are not in the chain - closed by CR-054

The chain now calls `Permits::acquire` per step. Live: case (d)'s 3rd call gets
`openai:gpt-6-luna:busy:500` with `queue_ms` 500, and case (f)'s `attempt_id` 1 gets
`openai:gpt-6-luna:fenced:0` and `status` `exhausted`, on both OSes.

## 5. No listener or `/healthz` - closed by CR-053

`toolaah-ai-adapter --config <site.toml> --prompts <dir>` binds the port in `[ai_adapter] url`
and serves `GET /healthz` and `POST /v1/extract`.

## 6. `openai:gpt-6-luna` always ends `error` - open, owner: OpenAI TLS CR

`openai::PlainHttpTransport` refuses every `https://` URL because the workspace has no TLS client,
so every call to `https://api.openai.com/v1/responses` ends `error` in under 1 s. The host also has
no `/run/secrets/openai_key`. Every live luna attempt is `error`, except with `cap_ms` 1 (case b),
where the 1 ms deadline wins and the outcome is `timeout` as the case expects. This is CR-054
defect b. Blocks case (a) (with defect 7).

## 7. `claude:haiku` cannot answer inside the cloud window - open, owner: Claude invocation CR

The step runs `claude -p --model haiku --output-format json`. On this PC one CLI run takes about
6.6 s of wall time (measured round 3: `duration_api_ms` 1191, so most of it is CLI start-up),
which is more than the whole 5.45 s cloud window. Every live haiku attempt ends `timeout` at about
5.4 s, so no case (a) job reaches `ok` and case (b) gets `claude:haiku:timeout` instead of `ok`.
The ruling keeps the 5.45 s cloud window, so this needs a faster haiku invocation (the Claude
invocation CR); it cannot be fixed in the smoke. Blocks cases (a) and (b).

## 8. No local model reachable from the host - open, owner: host-reachable qwen (U4.01 / a later decision)

`main.rs` dials the in-Compose `toolaah-qwen:8080` (constant, no site.toml key), and the host has
no `toolaah-qwen` image or other llama.cpp server. Every live `local` attempt ends `error` in under
0.5 s. Case (c) gets `local:error` instead of `local:ok`, and in case (e) the only local permit is
released at once, so the 2nd call also runs and ends `error`, not `busy`. Images stay placeholders
until U4.01 and there is no Docker on this PC, so this waits for U4.01 or a later decision on a
host-reachable qwen. Blocks cases (c) and (e). This is CR-054 defect d.

## 9. Live evidence

The logs and CSVs above are real runs against the live adapter, not skips. They exit non-zero
because of defects 6-8, and each failed check has a `BLOCKED` line naming its real attempts. A
green `linux-U2.13.log` / `windows-U2.13.log` needs those closed and this job rerun; the scripts
and tests need no change.

| Case | Real outcome (round 4, both OSes) | Owner |
|---|---|---|
| (a) jobs A, B, C | `exhausted`: luna `error`, haiku `timeout` ~5.43 s, local `error` | OpenAI TLS CR (6), Claude invocation CR (7) |
| (b) fall-through | luna `timeout` as expected, then haiku `timeout`, not `ok` | Claude invocation CR (7) |
| (c) local path | both cloud steps `skipped` as expected, then `local:error`, not `ok` | host-reachable qwen, U4.01 / later decision (8) |
| (d) cloud busy | PASS: 3rd call `openai:gpt-6-luna:busy:500` | - |
| (e) local busy | 2nd call `local:error`, not `busy` | host-reachable qwen, U4.01 / later decision (8) |
| (f) fenced | PASS: `openai:gpt-6-luna:fenced:0`, `exhausted` | - |
| 180 s run-time | PASS: 35682 ms (Linux), 38300 ms (Windows) | - |

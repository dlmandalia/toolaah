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

- Used `prompt_ver` `v1` and `schema_ver` `v1` for all three jobs, in both scripts and the test.
- `prompt_ver` must name a directory: the adapter's `FilePrompts` reads
  `prompts/<job_a|job_b|job_c>/<prompt_ver>/`, and only `v1` exists. The contract example
  `contracts/fixtures/endpoints/postExtract/request.json` uses `p1`/`s1`; with `p1` every step
  fails before a provider starts. The adapter does not check `schema_ver`; `v1` matches core
  (`crates/toolaah-core-bin/tests/wire_wa.rs`) and `tests/providers_chain.rs`.

## Running it live (round 3)

- Adapter, from this worktree (ruling 2101 item 1, ruling 0136 item 3):
  `toolaah-ai-adapter --config <tmp>/site.toml --prompts prompts`, where the temp site.toml holds
  only `[ai_adapter] url = "http://127.0.0.1:<port>"`. Round 3 used port 5180, round 4 port 6480.
- Smoke config: `--config <file>` or the uncommitted `ops/smoke/ai-chain.toml` with
  `[ai_adapter] url` set to that port.
- Windows with the adapter in WSL2: use `http://127.0.0.1:<port>`, not `localhost`. Windows
  resolves `localhost` to `::1` first and reached the WSL2 port only after about 2.3 s, so the 2 s
  `/healthz` probe skips. `127.0.0.1` answered in about 30 ms.
- pwsh 7 on this PC is `C:\toolaah-kitchen\tools\pwsh7\pwsh.exe` (about 1 min to start from WSL).
  The Windows host has no cargo, so the nextest step of `windows-U2.13.log` runs in WSL2 (as in
  `evidence/CR-054/windows.log`).
- The 4th Rust test runs each case group on its own task and prints `PASS <case>` or
  `FAIL <case>`, so a red case (a) no longer hides the results of (d), (e) and (f).

## Gaps found (for the merger)

Missing images, providers and wiring are listed in `evidence/U2.13/defects.md` (ruling 2101 item 4).
Round 3 live result on both OSes: (d) and (f) PASS; (a), (b), (c) and (e) FAIL because of defects
6-8 (openai has no TLS, the haiku CLI is slower than the cloud window, and there is no local model on the host).

Fixed in round 3: `ai-chain.ps1` sent a one-step chain (case e) as a JSON object instead of an
array, because `ConvertFrom-Json` unrolls a one-element array; the adapter answered 422. The chain
is now wrapped in `@(...)`.

## Round 4: amended acceptance (ruling 05-12 19:50 IST)

Lakshmana, deciding for Dipen, amended spec AC 4-7 (technical only; the 5.45 s cloud and 12 s local
windows stay). Round 4 rebased on `origin/main` 43fc105 and reran everything for real, with the
adapter from this worktree on `127.0.0.1:6480`:

- (d) cloud `busy`, (f) `fenced` and the 180 s run-time check PASS on Linux (35682 ms) and
  Windows (38300 ms).
- (a), (b), (c) and (e) FAIL. Each failed check has a `BLOCKED <case>: <real attempts string>`
  line at the end of `linux-U2.13.log` and `windows-U2.13.log`, copied from that run's CSV. The
  CSVs hold the real rows, including the `error` and `timeout` attempts.
- Owners (details in `defects.md` 6-8):
  - (a): the OpenAI TLS CR (luna always `error`) and the Claude invocation CR (haiku CLI start-up
    of about 6.6 s is longer than the 5.45 s window);
  - (b): the Claude invocation CR;
  - (c) and (e): a host-reachable qwen, U4.01 or a later decision (no local model on the host,
    images are placeholders, no Docker on this PC).
- Live-PASS evidence for AC 4-7 is DEFERRED, not waived. Rerun the smoke for real on a quiet host
  after those three follow-ups land, and again before G8. The scripts and `smoke_chain.rs` keep
  every assertion; nothing is mocked, loosened or skipped.

## Test isolation

`smoke_chain.rs` tests share the adapter's permits (cloud 2 / local 1), so parallel tests would
break cases (c), (d) and (e). Each live test holds the loopback port `127.0.0.1:47213` while it
runs; the OS frees it when the process ends, so nextest's per-process parallel runs serialize
without a stale lock. The lock is taken only after `/healthz` answers, so CI skips are unaffected.

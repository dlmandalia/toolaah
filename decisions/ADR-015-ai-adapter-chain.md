# ADR-015: ai-adapter service, provider chain and timeouts
Status: proposed (G3; reviewers Indrajit + Dipen). Supersedes the provider order in ADR-001 (rest of ADR-001 stands). Lakshmana 27-Nov: FR-13/FR-120 chain wins. v0.2: Indrajit G3 #1, #6, #7 applied.
Date: 2026-11-27 (IST) · Stage: G3 · Product: toolaah · Decider: Vishwakarma, following PRD v0.20 FR-13, FR-120, NFR-1

## Context
ADR-001: own frozen harness, code first, model for leftovers, primary OpenAI API, backup local Qwen, no Codex. PRD v0.20 (truth, Dipen 01:29) FR-13: default order ChatGPT subscription via Codex CLI -> Claude subscription via Claude Code CLI -> OpenAI API key -> local Qwen -> ask the WA group, order in Settings, core has no vendor code. FR-120: 8 s per cloud step, 12 s local, fall through on fail/timeout/limit, log each. NFR-1: WA text p95 <= 6 s, local 12 s, max < 60 s. CLIs cold-start a full agent per call.

## Decision
- **Separate container `ai-adapter` (Rust),** stateless, no DB access. API `POST /v1/extract {job, prompt_ver, schema_ver, input, ctx, chain[], deadline_ms, attempt_id}` -> `{status, json, provider, model, latency_ms, attempts[]}`.
- **Chain per job:** Settings `ai.chain.<job>` (`wa_intent`, `doc_extract`, `allot_extract`), sent by core each call. Default for every job = Dipen's FR-13 order. OPEN for Dipen (M4): `openai_api` first for `wa_intent`?
- **Fencing (R2 #2 / R2b):** the adapter keeps the highest `attempt_id` per message key; a call with a lower id is rejected and its providers are killed, so a superseded attempt cannot run AI beside a live one. Core cancels the task at `task_deadline`; `lease_until` = `task_deadline` + 5 s; take-over is CAS (ADR-017).
- **Concurrency (N1):** cloud permits 2, local Qwen permit 1 (serial). Fail fast `busy` if wait would exceed remaining - 1.0 s, then the next chain step. Queue wait (inside the adapter only) counts against `deadline_ms`. WA path is async (202 + outbox), so a slow AI call never blocks other messages.
- **Providers** implement one trait: `codex_cli`, `claude_cli` (subprocess, process group killed at deadline), `openai_api` (Responses, strict json_schema), `local_qwen` (llama-server json_schema), and test-only `mock` (deterministic fixtures, refused outside site role `test`; ADR-019). Same prompt files and compact-key wire schema for all.
- **Budgets (Lakshmana #1; PROVISIONAL until measured in shadow):** NFR-1 is reply latency (t0 webhook -> t7 send ack). Cloud steps 1-3 share **one 8 s window** (AI share **5.45 s** after hop budgets) with sub-caps: step 1 <= 3.0 s, step 2 <= 1.5 s, step 3 = rest and >= 1.0 s (Indrajit R2 N1). Local Qwen gets **12 s only after the cloud steps are exhausted**. Each step: `deadline_ms = min(step cap, window left, e2e remaining)`, e2e remaining = path deadline - elapsed - 2.15 s downstream reserve. Fall through on timeout, limit/quota, error, schema-invalid output. `exhausted` -> core asks the group, writes nothing. Holding reply at 45 s (FR-11); max < 60 s. Per-hop budgets: `03-hld-wa-path.md` §2.
- **Breaker:** a provider failing 3 times in 10 min is skipped for 5 min (logged `skipped`); order unchanged.
- **Prompt contracts:** jobs `wa_intent`, `doc_extract`, `allot_extract` (ai-prompts.md); files `prompts/<job>/v<N>/`; strict schemas; core re-validates and runs business checks; confidence < 0.7 or unsure -> ask. New version ships only at 100% golden set.
- **Payload (FR-63, F15):** photos and PDFs go to the adapter only as leftovers. Code-first PDF text is a Rust crate (`pdf-extract` or `lopdf`, MIT/Apache-2.0) in the M28 ingest worker; **no poppler/pdftotext** in core or any image. If the crate fails or the layout is unknown, the adapter reads the PDF by sha256. NFR-6 = no loose files: media is in the DB/object store with retention (ADR-016) and passed by digest. Never Aadhaar, collector ID, ledger, secrets. Every attempt logged with provider, model, latency, tokens/cost (NFR-7).

## Consequences
- Settings can reorder providers with no release; core stays vendor-free.
- Risk: CLI cold start (p95 6-15 s) may use the whole shared cloud window, so `openai_api` is rarely reached in time. Shadow bench before G7: n >= 100 per provider per job, p95. If missed, Dipen may move `openai_api` first for `wa_intent` (Settings only).
- Subscription ToS/limit risk accepted by Dipen (PRD §1).
- ai-adapter image carries Node (Claude CLI); tension noted in ADR-013.
- Rejected: vendor SDKs in core; one long-lived agent session; parallel fan-out to all providers (cost, plan limits).

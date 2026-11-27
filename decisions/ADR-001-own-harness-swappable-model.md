# ADR-001: Own narrow bullion harness with a swappable model adapter
Status: accepted
Status: Superseded in part by ADR-015 (provider order)
Date: 2026-11-26 (IST) · Stage: G1 (pre-BRD input; ratify at G3) · Decider: Dipen (answers via Hanuman 22:39 / 22:40 IST), recorded by Lakshmana
## Context
Dipen 20:18 IST: do not use Hermes, ChatGPT, Codex or Claude Desktop. Hermes slowed because it created its own skills and memory. Every WhatsApp reply must come in under 60 s; users skip the bot DO today because it is too slow. Dipen 22:39: cloud AI is OK, with local Qwen as backup.

## Decision
- Build our own **narrow, frozen, bullion-only harness** inside the Rust core. It is not an agent.
- **No self-learning, no skill or memory creation**, no disk writes except logs and shipped release files. Enforced in code (no file-write API in the harness).
- **Stateless per message.** Context = DB lookups only (aliases, open serials of the named party, quoted message).
- **Deterministic parser first** (regex, commands, alias table). The model is called only for leftovers, with a **frozen versioned prompt + JSON output schema**.
- **Code validates, then writes.** Every number in the output must appear in the message; party must be an approved alias; ranges checked. The model never writes, computes or decides. Model-made writes need a preview and a human `ok`.
- **Swappable adapter:** one interface, providers in config. **Primary: cloud API. Backup: local Qwen3.5-4B** on Dipen's PC (9B if accuracy falls short). Cloud 8 s timeout, then local 12 s, then ask in the group, no write. Watchdog posts a holding reply by 45 s.
- **Ambiguous number (MCX vs net): block, ask in the group, no write** (Dipen 22:40).
- **Versioned releases:** `rules_ver`, `prompt_ver`, `schema_ver` (plus provider and model) are stamped on every event and parse result. A change is a deliberate release that passes the **golden message set** in CI at 100% first. Rollback = move the version pointer.
- Cloud payload limit: prompt, one message, quoted text, small DB lookup. Never KYC/Aadhaar, files, the ledger or payment data.

## Consequences
- Fast leftover handling (1–3 s cloud) without needing the PC awake; the PC is only a backup.
- We own the prompt, schema and test set, and must maintain the golden set from the LKS chat export.
- Cloud vendor is **OpenAI small-model class** (Dipen 22:46, 5B), still swappable by config. Local backup remains Qwen3.5-4B on the primary PC.
- Rejected: Hermes/ChatGPT/Codex/Claude Desktop as runtime or UI; a general agent with memory; local-only model (10–30 s on CPU risks the SLA).

## Evidence / links
- `/workspace/bullion/no-excel-structure.md` (Harness, §4)
- `/workspace/bullion/local-llm-feasibility.md`
- `/workspace/kitchen/fast-path-bullion/decisions/ADR-001-fp001-purchase-blank-mcx.md` (deterministic parser first, purchase fallback)

## Note (Lakshmana 27-Nov IST)
NFR-6 / "never files": no loose files. Photos and PDFs (FR-63) go to the AI adapter. Media is stored in the DB/object store with retention (ADR-016). Collector ID/Aadhaar never sent.

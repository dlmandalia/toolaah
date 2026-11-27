# HLD: toolaah (slug no-excel-bullion; G3, track L) v0.6, 27-11-26
Vishwakarma. Truth: 01-brd.md v0.11, 02-prd.md v0.20, 02-prd-channels.md v0.20 (Dipen 01:29); ADR-001..019. v0.2 fixes Indrajit G3 (16 findings; log `_reviews/vishwakarma-g3-fixes.md`). UI handoff, DO samples = rough refs. Split by cap (ADR-004): this file + `03-hld-deploy.md` (Docker, no env, hardware) · `03-hld-channels.md` (WA words, AI chain, vaults) · `03-hld-modules.md` (modules, contracts) · `03-hld-waves.md` (DAG, waves, merge order) · `03-hld-nfr.md` (NFR trace) · `03-hld-wa-path.md` (WA latency, claim state machine) · `03-hld-test.md` (hot-path freeze, test stack, AI mock, fake clock). ASSUMPTION = marked `A:`. Naming (Dipen 01:38): product `toolaah`; repos `dlmandalia/toolaah`, `dlmandalia/toolaah-holdout`; images/services/modules `toolaah-<name>`; Compose project `toolaah`; local `C:\toolaah`. Prose short names: core = toolaah-core, ai-adapter = toolaah-ai-adapter, wa-bridge = toolaah-wa-bridge.

## 1 Principles
1. **API-first, one writer (FR-1, ADR-003).** `core` (Rust) owns the only DB login with write grants. wa-bridge and UI call `/v1/*` over HTTP; no other write path exists: no DB login for people/bots, sheet is a read-only mirror (FR-106), ai-adapter has no DB access, renderers return bytes to core.
2. **Code first, AI for leftovers (ADR-001, ADR-015).** AI fills a JSON form; core validates and writes.
3. **Every write = 1 txn = rows + 1 ledger event + outbox rows**, committed with `synchronous_commit=on` (remote flush) to the VPS standby (`db.sync_mode = vps` => `FIRST 1 (vps)`, ADR-006/008). VPS or link down => **503 / 3001 `QUORUM_LOST`**; in-flight COMMIT => **503 / 3006 HELD**; never async. Blobs (paced <= 64 KB chunks) and CPU work stay outside the head-lock txn (ADR-017).
4. **Contracts first.** `contracts/` (OpenAPI, JSON Schema, SQL, port traits) frozen in wave 0; modules build in parallel against it (ADR-012).

## 2 Components and boundaries
|id|Component|Runs|Owns|Talks to|
|---|---|---|---|---|
|C1|toolaah-postgres (PG 16) primary|PC|all business data, ledger, doc blobs|C2 only (localhost)|
|C1s|toolaah-postgres sync standby|VPS (Win Server 2022; Linux PG in WSL2, or Linux host PENDING)|WAL replay|C1 via Tailscale|
|C2|toolaah-core (Rust, axum, tokio)|PC|API, domain, alloc, ingest (M28 Rust PDF crate), render, outbox, scheduler, sheet, UI static|C1, C3, Sheets API, vault delivery|
|C3|toolaah-ai-adapter (Rust + provider CLIs)|PC|provider chain, timeouts, AI audit records (returned to C2)|Codex CLI, Claude CLI, OpenAI API, C4|
|C4|toolaah-qwen (llama-server, C++)|PC|local model|C3|
|C5|toolaah-wa-bridge (Node, edge)|wa-vm|allowlist, kill switch, msg_id dedupe, durable queue, holding reply, send/react|GOWA, C2 (Tailscale)|
|C6|GOWA (existing)|wa-vm|WA session|C5|
|C7|toolaah-ui (React static)|served by C2|screens; writes via `/v1` only|C2|
Host services (not Compose): Tailscale only (on Windows: `tailscaled` as a Windows service, starts at boot; compose sits behind the host tailnet, `03-hld-deploy.md` §3). v1 has no login and no public exposure; cloudflared is off (ADR-002 amendment).

```mermaid
flowchart LR
  WA[WhatsApp groups] --> C6[GOWA] --> C5[toolaah-wa-bridge]
  C5 -- "POST /v1/wa/inbound" --> C2[toolaah-core]
  C5 -- "GET /v1/wa/outbox long-poll" --> C2
  UI[UI browser] -- "/v1/* JSON" --> C2
  C2 -- "POST /v1/extract" --> C3[toolaah-ai-adapter]
  C3 --> C4[toolaah-qwen]
  C3 --> Cloud[Codex / Claude / OpenAI]
  C2 -- "SQL, sync commit" --> C1[(toolaah-postgres primary)]
  C1 -- WAL --> S1[(VPS standby)]
  C2 -- "outbox worker" --> Sheet[Google Sheet mirror]
  C2 -- "outbox worker" --> Vault[vault delivery]
```

## 3 Data flow
In: WA msg -> C5 queue (fsync) -> C2 `wa_inbound` claim txn -> **202 + 👀** -> parser (M24) -> [AI via C3 if stuck] -> validate -> write txn -> ledger event + outbox -> reply, 👍 or ask via outbox long-poll (`03-hld-wa-path.md`). Out: outbox rows -> workers: WA sends (C5 long-poll), doc render, vault delivery, sheet mirror, digest/reminders. UI: `/v1` JSON; reads from DB views; history from `event`. Docs and inbound media (photos/PDFs/xlsx <=10 MB) go to a content-addressed `asset` as **paced chunk txns of <= 64 KB** (sync-committed, no head lock) plus a complete marker; the event txn stores only the sha256 (no loose files; retention Setting; unreferenced blobs GC; ADR-016), so RPO=0 covers them. PDF text is extracted in M28 (`pdf-extract` or `lopdf`); leftovers go to the AI adapter by digest (FR-63).

## 4 Request walkthrough
WA: "1 peti -400 Usha Jwels" in LKS Bullion. UI: edit premium of #108 (expected_version 1).
```mermaid
sequenceDiagram
  autonumber
  participant G as GOWA
  participant B as toolaah-wa-bridge
  participant C as toolaah-core
  participant A as toolaah-ai-adapter
  participant P as toolaah-postgres
  participant S as standby
  participant U as toolaah-ui
  G->>B: webhook msg_id, chat_jid, sender, text (t0)
  B->>B: allowlist, dedupe msg_id, fsync QUEUED (t1), start 45 s timer
  B->>C: POST /v1/wa/inbound (Idempotency-Key=msg_id) (t2)
  C->>P: own txn (no ledger_head): msg_claim IN_PROGRESS, lease=task_deadline+5s, attempt_id
  C-->>B: 202 IN_PROGRESS + react 👀 (within 300 ms)
  C->>C: route group (FR-60), parse: peti 1, prem -400, party USHA (t3)
  opt parser stuck
    C->>A: POST /v1/extract wa_intent (chain per job, deadline_ms)
    A-->>C: json + provider + latency (t4)
  end
  C->>P: BEGIN, msg_claim FOR UPDATE + attempt_id check, insert trade #108 with unique dup_key, ledger_head FOR UPDATE, event, outbox, msg_claim DONE
  P->>S: WAL
  S-->>P: flushed (synchronous_commit=on)
  P-->>C: COMMIT ok (t5), Notify outbox
  B->>C: GET /v1/wa/outbox (long-poll)
  C-->>B: reply "#108 MCX pending" + react 👍 (t6)
  B->>G: send, ack outbox id, DONE (t7)
  U->>C: PATCH /v1/trades/108 {premium:-450} If-Match: 1
  C->>P: BEGIN, trade FOR UPDATE, version=1 ok, update v2, ledger_head, event(source=ui), outbox(reallot)
  P->>S: WAL
  S-->>P: flushed
  P-->>C: COMMIT returns (UI/outbox ack at COMMIT, M2)
  C-->>U: 200 trade v2, reallot_state=PENDING (stale If-Match: 409, no write)
  C->>C: M12 re-allot after COMMIT (snapshot, solve, own txn)
  C-->>U: SSE /trades/108/events reallot_state=DONE (UI may GET /trades/108)
```
Timing: WA reply t0->t7 (`03-hld-wa-path.md` §1-2, PROVISIONAL). UI save p95 20+10+200+10=**240 ms** (cap 300). Re-allot after COMMIT p95 about **680 ms** (LLD hop sum, `00-walkthrough` §4; cap 1.5 s, hard 3 s); UI: SSE `GET /v1/trades/{id}/events`, GET poll fallback. Never cancel COMMIT; ack at COMMIT return (M2); `flush_lsn` gate only for UNKNOWN/startup.

## 5 Threading and concurrency (ADR-003, ADR-017)
- core: one tokio multi-thread runtime (workers = min(cores, 8)). DB pool 16 split **writes 8 / reads 6 / outbox 2** (F12); long-poll holds no conn. Edge: `LoadShed -> ConcurrencyLimit(64)` -> 503 `BUSY` (F10). CPU: default tokio blocking pool; two `Semaphore(1)` around `spawn_blocking` (`solver` M11; `render` M15 + M28 parse). M28 = child `core-bin --ingest`, 1 warm worker, kill 3 s. Arenas only in sync scopes, released before any `.await` (F13).
- Head-lock rule: no I/O or CPU work > 10 ms while holding `ledger_head`. Blobs are paced <= 64 KB chunk txns + complete marker. Re-allot runs **after save COMMIT** (snapshot, solve, own txn, re-check versions). **Never cancel COMMIT**; if the client deadline fires, outcome is UNKNOWN and the bridge goes HELD. Ack at COMMIT return (M2); `flush_lsn` gate only for UNKNOWN/startup (ADR-018).
- WA claims: `msg_claim` IN_PROGRESS (`lease_until` = `task_deadline` + 5 s, no `ledger_head`) in its own short txn; task cancelled at `task_deadline` (t0 + 57.85 s); CAS take-over on expired lease; sweeper every 10 s; never hold a txn or connection across AI (`03-hld-wa-path.md` §1, §4).
- NFR-25: unique index `trade(dup_key) WHERE source='wa' AND state<>'VOID'`, dup_key = hash(party, commodity, qty, prem, trade_day); a conflict = hold + ask; a "distinct" answer adds `dup_seq`. In the G4 model-check.
- Races: `SELECT .. FOR UPDATE` on trade/bar rows; partial unique index `allocation(bar_id) WHERE state<>'REVERSED'` (NFR-16, NFR-24); doc/serial numbers from a locked `series` row in-txn (no gaps on rollback, FR-47).
- Ledger order (ADR-017, F8): lock `ledger_head` last. Total order: msg_claim -> trade -> receipt -> bar -> allocation -> excess_entry -> doc -> doc_version -> series -> ask -> setting -> ledger_head; same-table rows `ORDER BY id`; `lock_timeout` = remaining deadline. Writes ~15-20/s at 50 ms flush RTT.
- Outbox: `FOR UPDATE SKIP LOCKED`; at-least-once; dedupe on outbox id; table = truth; Notify = wake only, poll catches up (`enable()` first, F11; LLD #11). Partial index on live rows; backoff 1 s x2 to 5 min + jitter, DEAD after 10; prune DONE > 90 d (F14).
- Crash (NFR-18): no state outside the txn; renders re-run from outbox; wa-bridge replays its queue with same msg_id.

## 6 Language split and portability (ADR-013)
ADR-013 accepted (Lakshmana 27-Nov): Rust for our own code; C++23 rejected. Node only in wa-bridge and for the Claude CLI shell-out; GOWA (Go) is an external binary on wa-vm. Postgres (C) and llama.cpp (C++) stay as dependencies. UI Node is build-time only. No JVM/.NET/Python at run time. **Licence (F15):** PDF text uses `pdf-extract` or `lopdf` (MIT or Apache-2.0) in the M28 ingest worker; Vibhishana to confirm. No poppler/pdftotext in any image. Portability: Linux containers; Windows = Docker Desktop WSL2, volume on WSL ext4 (ADR-008); same Compose and tests both OS (NFR-4).

## 6a Factory and trade entity
- **ADR-009 factory:** every W0-W3 unit (`03-hld-waves.md`) is one Claude `builder` session; `test-writer` writes hidden tests per FR in `dlmandalia/toolaah-holdout` from `contracts/` only; `reviewer` (spec, quality) and `ui-checker` (M32) gate; auto-merge on hidden-gate + reviews + Linux/Windows CI. Bots write docs only. Module ids map 1:1 to `tasks.md` groups (G4).
- **ADR-010 one trade:** one `trade` table (`side` buy|sell, `pricing_type` FIXED_MCX | UNFIXED_MCX_LATER | OUTRIGHT | SPOT_USD, `trade_type`, one `counterparty_id`, `commodity_id`, qty in base unit, `version`); `party` + `party_role` for clients and suppliers; `allocation` one row per bar both sides; status from the view. Owned by M09 (trade), M07 (pricing), M08 (tax), M12 (alloc). Side fix = reversing event + new trade; old serial VOID.

## 7 Resolved (Lakshmana 27-Nov)
1. FR-13/FR-120 chain wins. ADR-015 supersedes ADR-001's provider order. 8 s / 12 s / NFR-1 p95 6 s budgets are PROVISIONAL until measured in shadow.
2. FR-63 wins: photos and PDFs go to the AI adapter. NFR-6 and ADR-001 "never files" = no loose files; media is stored in the DB/object store with retention (ADR-016). Collector ID/Aadhaar never sent.
3. v1 has no login and no public exposure: tailnet (Tailscale) only; cloudflared is off (ADR-002 amendment).
4. Language split accepted (ADR-013): Rust for our own code; Node only in wa-bridge and the Claude CLI shell-out; GOWA (Go) is an external binary.
5. Indrajit G3 #1/#7: one shared 8 s cloud budget, Qwen 12 s only after cloud is exhausted; Dipen default order kept, chain per job in Settings.

## 8 Conflicts / open items
1. **OPEN (Dipen, M4):** should `openai_api` go first for `wa_intent`? Default stays FR-13 order until he answers.
2. FR-99 (an edited DO gets a new number; the old one is burned) vs 07-test-plan GC-05(e) "same no. vN+1": HLD follows FR-99 (03-hld-channels §4); Sushena to update GC-05(e).
3. Windows primary fsync honesty: power-pull test or qualified NVMe list before go-live (ADR-018).
4. WA words cancel / DO / done / spot stay PROPOSED in `03-hld-channels.md` §1; Dipen confirms them at the G3 review.
5. ADR-009 and factory-pack.md still name repos `neb`/`neb-hidden`; rename to `dlmandalia/toolaah`/`toolaah-holdout` (owner Lakshmana). gates.md still says "per-site .env"; ADR-014 is no-env. Also open: Q8 (issuers, DO seeds), Q12 (VPS city, nested virt, Linux-host cost if no virt, SSD, provider), vault names (FR-122), Windows CI runner on Dipen's PC. command-flows cites retired FR-8/21/27/29 (now FR-108/83-84/92/93).

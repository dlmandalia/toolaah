# toolaah HLD part: modules and contracts (G3) v0.6, 27-11-26
Part of `03-hld.md`. Strategy: ADR-012. Waves/DAG: `03-hld-waves.md`. Repo `dlmandalia/toolaah` (local `C:\toolaah`; holdout tests `dlmandalia/toolaah-holdout`) (ADR-009). Module and crate names are `toolaah-<module>`. Unit = 1 Claude builder session, 300-800 LOC incl. tests, <= 4 h, own files only.

## 1 Contracts package (M00, wave 0, frozen as tag `contracts-v1`)
|path|content|
|---|---|
|`contracts/openapi/core-v1.yaml` + `paths/{trades,parties,stock,alloc,docs,do,delivery,recon,asks,settings,vaults,read,wa,extract}.yaml`|every `/v1` endpoint, problem+json errors; `paths/extract.yaml` = `POST /v1/extract` (U0.3; 04-lld api §3)|
|`contracts/sql/NNNN_*.sql`|all tables, views (ADR-004 delivered/pending), grants (no UPDATE/DELETE on `event`), partial unique indexes|
|`contracts/schemas/*.json`|event payloads, wa inbound/outbox, ai jobs A-C, template models, settings keys, `site.schema.json`|
|`contracts/ports/` (crate `toolaah-ports`)|Rust traits per module + DTOs + `mockall` mocks (feature `mock`)|
|`contracts/clock/` (crate `toolaah-clock`)|`Clock` port: `SystemClock` (binaries only) + `FakeClock` (tests); no direct system-time calls anywhere else (03-hld-test §4)|
|`contracts/hot-paths.toml`|hot-path module list for 100% coverage and freeze (03-hld-test §1)|
|`contracts/types/` (crate `toolaah-types`)|Money (i64 paise), Qty (i64 at 1e-4 base unit), exact unit conversion, ids, versions|
|`contracts/errors.toml`|error codes: VERSION_STALE 409, DUPLICATE_HELD, 3001 QUORUM_LOST 503, 3006 HELD 503, VALIDATION, BLOCKED_DO, AMBIGUOUS|
|`contracts/fixtures/`|golden JSON per endpoint + PRD fixtures (FR-58 spot, FR-45 rounding, FR-15 tolerance)|
Generated, never hand-edited (CI diff check): `crates/toolaah-api/src/gen/`, `toolaah-ui/src/api/gen/`, `toolaah-wa-bridge/src/gen/`.

**Headers (all writes):** `Idempotency-Key` (WA msg_id or UI request id; NFR-17), `If-Match: <version>` on edits (FR-10), `X-Source: wa|ui`, `X-Actor` (WA number or `ui`), `X-Msg-Id`, `X-Elapsed-Ms`, `X-Budget-Ms` (relative since t0; F9), `X-Parse: code|ai;provider;model;prompt_ver;schema_ver`. bridge->core: `Authorization: Bearer` from secret file + tailnet ACL.

**Core endpoints (v1):** `POST /wa/inbound` -> 202 `{state, eyes}` or 200 stored result (03-hld-wa-path §3-4); `GET /wa/outbox?cursor` (long-poll; outbox table = source of truth, NOTIFY = wake-up only, poll catches up on LISTEN loss; LLD #11), `POST /wa/outbox/{id}/ack`; `POST|PATCH /trades[/{id}]`, `GET /trades/{id}` (returns `reallot_state` PENDING|DONE; ETag bumps on DONE), `GET /trades/{id}/events` (SSE `reallot_state`; UI may poll GET as fallback), `POST /trades/{id}/fix|cancel|side-fix|premium`; `POST|PATCH /parties[/{id}]`, `/parties/{id}/aliases|numbers|gst-cos`; `POST /receipts`, `PATCH /bars/{id}`, `POST /bars/{id}/same-distinct`; `POST /allotments/run|manual` (Path B upload), `GET /allotments/impact`; `POST /dos`, `POST /dos/{id}/approve`, `GET /docs/{id}/v/{n}/file`; `POST /deliveries`; `POST /recon/eod`; `POST /asks/{id}/answer`; `GET|PATCH /settings/{key}`, `/vaults`, `/issuers`, `/templates`; `GET /dashboard`, `/status`, `/pending`, `/events`; `GET /healthz|readyz`; test builds only: `POST /test/clock`. ai-adapter (`paths/extract.yaml`, U0.3): `POST /v1/extract {job, prompt_ver, schema_ver, input, ctx, chain[{provider, cap_ms}], claim_key, attempt_id, cloud_window_ms, local_deadline_ms}` -> `{status: ok|exhausted, json, provider, model, latency_ms, queue_ms, attempts[]}` (04-lld/00-contracts-api.md §3; 03-hld-channels §2).

## 2 Modules
Each owns only `Owns`; depends at compile time on `toolaah-ports`/`toolaah-types` only; wiring deps (W2) listed.
|id|module|Owns|public contract (port)|wiring deps|W1 units|FR / NFR|
|---|---|---|---|---|---|---|
|M01|toolaah-db|`crates/toolaah-db/`|`Db::tx()`, quorum probe|-|1|NFR-8,18|
|M02|toolaah-ledger|`crates/toolaah-ledger/`|`Ledger::append`, `reverse`, `verify_chain`|M01|2|FR-2,67; NFR-18|
|M03|toolaah-idem|`crates/toolaah-idem/`|`Idem::claim(key, t0)` -> IN_PROGRESS(lease=task_deadline+5s, attempt_id) or DONE(result), `finish(attempt_id)`, `cas_takeover()`, `sweep()` (every 10 s), `dup_key()`|M01|1|NFR-17,25|
|M04|toolaah-settings|`crates/toolaah-settings/`|`SiteConfig::load`, `Settings::get/set` (versioned)|M01,M02|2|FR-96; NFR-23|
|M05|toolaah-party|`crates/toolaah-party/`|`PartyService`, `AliasMatcher`|M01,M02|2|FR-74,105|
|M06|toolaah-commodity|`crates/toolaah-commodity/`|`Units::convert`, commodity rows|M04|1|FR-34,38,39,77,97|
|M07|toolaah-pricing|`crates/toolaah-pricing/` (pure)|`price(trade)->Net`, `round_inr`|M06|3|FR-45,58,78|
|M08|toolaah-tax|`crates/toolaah-tax/` (pure)|`tax(side, taxable, profile)`|-|1|FR-59|
|M09|toolaah-trade|`crates/toolaah-trade/`|`TradeService` create/edit/fix/cancel/total/more/side-fix|M02,M05,M07,M08|4|FR-7,16,17,48,50,57,68-71,101,104|
|M10|toolaah-stock|`crates/toolaah-stock/`|`StockService` receipt, tolerance, dup bar|M02,M06|2|FR-15,51,102,103|
|M11|toolaah-alloc-engine|`crates/toolaah-alloc-engine/` (pure)|`solve(input)->plan` FIFO, least excess, pins|-|3|FR-18,82-84|
|M12|toolaah-alloc|`crates/toolaah-alloc/`|`AllocService` commit, re-allot, Path B|M02,M10,M11,M13|3|FR-22,85,112-114; NFR-16,24|
|M13|toolaah-excess|`crates/toolaah-excess/`|`ExcessLedger` per legal co, 4 dp|M02|1|FR-86,87|
|M14|toolaah-docs|`crates/toolaah-docs/`|`DocStore` vN+1, sha256, `Series::next`|M01,M02|2|FR-26,47,99,123|
|M15|toolaah-render|`crates/toolaah-render/` (pure)|`render(kind, model, template)->bytes`|-|5|FR-93,100,115,118,121|
|M16|toolaah-do|`crates/toolaah-do/`|`DoService` checks, pack, approve|M14,M15,M17,M20|3|FR-25,89-91,94|
|M17|toolaah-vault|`crates/toolaah-vault/`|`VaultDelivery`, `TemplateStore`|M14|3|FR-92,119,121,122|
|M18|toolaah-delivery|`crates/toolaah-delivery/`|`DeliveryService` handover, extra/short|M09,M12|2|FR-55,56,79,80|
|M19|toolaah-recon|`crates/toolaah-recon/`|`Recon::eod`, `nightly`|M12,M14,M27|2|FR-28,81|
|M20|toolaah-asks|`crates/toolaah-asks/`|`Asks::open/answer` Q-nnn|M02|2|FR-5,75|
|M21|toolaah-outbox|`crates/toolaah-outbox/`|`Outbox::enqueue`, workers, scheduler|M01|3|FR-11,65,72|
|M22|toolaah-notify|`crates/toolaah-notify/`|confirmations, group notes, file sends|M20,M21|2|FR-73,88,116,117|
|M23|toolaah-wa-parse|`crates/toolaah-wa-parse/` (pure)|`parse(text, ctx)->Intent` (03-hld-channels §1)|-|6|FR-60,70,71,108,109|
|M24|toolaah-wa-flow|`crates/toolaah-wa-flow/`|`/wa/inbound` orchestration, 👀/👍|M03,M23,M29,M09..M22|2|FR-61,62,64,110,111|
|M25|toolaah-api|`crates/toolaah-api/`|axum routes; `LoadShed -> ConcurrencyLimit(64)` -> 503 BUSY|all services|6|FR-1,10,30,95|
|M26|toolaah-read|`crates/toolaah-read/`|views `v_trade_position`, `v_pending`, `v_dashboard_party_period`; indexes `event(object_type, object_id, seq)`, `trade(party_id, trade_date)`, `allocation(trade_id)`; G4 bench at 5-yr data (Indrajit #16)|M01|2|FR-33,62|
|M27|toolaah-sheet|`crates/toolaah-sheet/`|mirror, import, shadow diff, rollback|M01,M02|4|FR-41,66,98,106,107|
|M28|toolaah-ingest|`crates/toolaah-ingest/`|child `core-bin --ingest` (1 warm worker, kill 3 s): `pdf-extract` or `lopdf` (MIT/Apache) + regex, xlsx; no poppler; fallback = AI reads the PDF|-|2|FR-63,112|
|M29|toolaah-ai-adapter|`toolaah-ai-adapter/`|`POST /v1/extract`, per-job chain, cloud permits 2 / local 1 (fail-fast `busy`), `mock` provider|-|7|FR-13,120; NFR-6|
|M30|toolaah-prompts|`prompts/`|job A-C v1 + golden sets|-|3|FR-13|
|M31|toolaah-wa-bridge|`toolaah-wa-bridge/`|GOWA webhook, queue, long-poll client|-|4|FR-11,76; NFR-17|
|M32|toolaah-ui|`toolaah-ui/src/` (by screen dir)|generated API client only|M25|13|FR-4,30,33 (ui-gap steps 1-16)|
|M33|toolaah-deploy|`deploy/`|compose, images, site config, pg init|-|4|NFR-11,13,15,20-23|
|M34|toolaah-ops|`ops/`|promote, WAL archive, model-check|M33|3|NFR-8,10|
|M35|toolaah-metrics|`crates/toolaah-metrics/`|latency, RSS, AI cost|M01|1|NFR-1,2,7,19|
|M36|toolaah-e2e|`tests/e2e/`, `toolaah-gowa-stub/`|golden WA replay, latency t0-t7, cross-OS; `compose.test.yml` is U0.9|all|3|NFR-1,2,4|
|M37|toolaah-core-bin|`crates/toolaah-core-bin/`|lib + thin main, `--config`, `--ingest`, `build.rs` registries|all|0 (W2: 3, U2.01-03)|NFR-5,19|
Total: 37 modules + M00; W1 = 110 units (~55k LOC). File lists per unit go into `tasks.md` (Nila, G4); same `[P1]` group never shares a file.

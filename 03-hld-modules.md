# toolaah HLD part: modules and contracts (G3) v0.11, 27-11-26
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
|**CR-027** (delta v0.27, additive, `contracts-v1.1`)|new files only: `paths/notes.yaml`, `sql/0200_note.sql`, event schemas, `qty_cut` intent, ask `settle_prem`, ports; **no W1 `lib.rs`** (U2.37 after W1; 03-hld-delta-v027 §1, T4)|
|**CR-028** (additive, do not edit W0)|`sql/0201_do_number.sql` (`do_number.rev`, unique `(series_id,n,rev)`). Owner: **U2.37** (schema; M00 merges). W1 M16 unchanged until **U2.38** (M16 DO `-Rn` consumer, FR-99, G8)|
|**CR-029** (delta v0.32, additive, `contracts-v1.2`)|new files only: contacts SQL, `party_send_switch(party_id, send_on, version)` at F8 party slot (no switch on `party_contact`), settings keys (gate, wording, product list; paced N/min only after explicit UI release), outbox kinds + `HELD_GATED`, held-list send/drop, FR-133 confirm + approval text, events, ports, paths; `GatedRow` minted in toolaah-outbox (not contracts); **no W1 `lib.rs`** (U2.39 after W1; `03-hld-delta-v032.md` §1)|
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
|M04|toolaah-settings|`crates/toolaah-settings/`|`SiteConfig::load`, `Settings::get/set` (versioned); global send gate, payable wording, product list (U2.41)|M01,M02|2 (W2: U2.41)|FR-96,131,133,134; NFR-23|
|M05|toolaah-party|`crates/toolaah-party/`|`PartyService`, `AliasMatcher`; `party_contact` 1:N + `party_send_switch` per party (U2.40)|M01,M02|2 (W2: U2.40)|FR-74,105,132|
|M06|toolaah-commodity|`crates/toolaah-commodity/`|`Units::convert`, commodity rows|M04|1|FR-34,38,39,77,97|
|M07|toolaah-pricing|`crates/toolaah-pricing/` (pure)|`price(trade)->Net`, `round_inr`|M06|3|FR-45,58,78|
|M08|toolaah-tax|`crates/toolaah-tax/` (pure)|`tax(side, taxable, profile)`; confirmation payable calc (U2.42)|-|1 (W2: U2.42)|FR-59,45,130|
|M09|toolaah-trade|`crates/toolaah-trade/`|`TradeService` create/edit/fix/cancel/total/more/side-fix; product from list; complete -> confirm enqueue (U2.43)|M02,M05,M07,M08|4 (W2: U2.43)|FR-7,16,17,48,50,57,68-71,101,104,73,134|
|M10|toolaah-stock|`crates/toolaah-stock/`|`StockService` receipt, tolerance, dup bar|M02,M06|2|FR-15,51,102,103|
|M11|toolaah-alloc-engine|`crates/toolaah-alloc-engine/` (pure)|`solve(input)->plan` FIFO, least excess, pins|-|3|FR-18,82-84|
|M12|toolaah-alloc|`crates/toolaah-alloc/`|`AllocService` commit, re-allot, Path B|M02,M10,M11,M13|3|FR-22,85,112-114; NFR-16,24|
|M13|toolaah-excess|`crates/toolaah-excess/`|`ExcessLedger` per legal co, 4 dp|M02|1|FR-86,87|
|M14|toolaah-docs|`crates/toolaah-docs/`|`DocStore` vN+1, sha256, `Series::next`|M01,M02|2|FR-26,47,99,123|
|M15|toolaah-render|`crates/toolaah-render/` (pure)|`render(kind, model, template)->bytes` (CN/DN PDF is U2.35, post-COMMIT)|-|5 (W2: U2.35)|FR-93,100,115,118,121,127|
|M16|toolaah-do|`crates/toolaah-do/`|`DoService` checks, pack, approve|M14,M15,M17,M20|3|FR-25,89-91,94|
|M17|toolaah-vault|`crates/toolaah-vault/`|`VaultDelivery`, `TemplateStore`; deliver accepts only `GatedRow` (ADR-021)|M14,M21|3 (W2: U2.39 stubs)|FR-92,119,121,122,118|
|M18|toolaah-delivery|`crates/toolaah-delivery/`|`DeliveryService` handover, extra/short; `cut_fence` (U2.30)|M09,M12|2 (W2: U2.30)|FR-55,56,79,80,126|
|M19|toolaah-recon|`crates/toolaah-recon/`|`Recon::eod`, `nightly`|M12,M14,M27|2|FR-28,81|
|M20|toolaah-asks|`crates/toolaah-asks/`|`Asks::open/answer` Q-nnn|M02|2|FR-5,75|
|M21|toolaah-outbox|`crates/toolaah-outbox/`|`Outbox::enqueue`, workers, scheduler; handoff choke; `GatedRow` minted here (private ctor, U2.44, ADR-021)|M01,M04,M05|3 (W2: U2.44)|FR-11,65,72,132,133|
|M22|toolaah-notify|`crates/toolaah-notify/`|confirmations, group notes, file sends; AMS confirm format (U2.43)|M20,M21,M08|2 (W2: U2.43)|FR-73,88,116,117,130,131|
|M23|toolaah-wa-parse|`crates/toolaah-wa-parse/` (pure)|`parse(text, ctx)->Intent` (03-hld-channels §1)|-|6|FR-60,70,71,108,109|
|M24|toolaah-wa-flow|`crates/toolaah-wa-flow/`|`/wa/inbound` orchestration, 👀/👍|M03,M23,M29,M09..M22|2|FR-61,62,64,110,111|
|M25|toolaah-api|`crates/toolaah-api/`|axum routes; `LoadShed -> ConcurrencyLimit(64)` -> 503 BUSY|all services|6|FR-1,10,30,95|
|M26|toolaah-read|`crates/toolaah-read/`|views `v_trade_position`, `v_pending`, `v_dashboard_party_period`; indexes `event(object_type, object_id, seq)`, `trade(party_id, trade_date)`, `allocation(trade_id)`; G4 bench at 5-yr data (Indrajit #16)|M01|2|FR-33,62|
|M27|toolaah-sheet|`crates/toolaah-sheet/`|mirror, import, shadow diff, rollback|M01,M02|4|FR-41,66,98,106,107|
|M28|toolaah-ingest|`crates/toolaah-ingest/`|child `core-bin --ingest` (1 warm worker, kill 3 s): `pdf-extract` or `lopdf` (MIT/Apache) + regex, xlsx; no poppler; fallback = AI reads the PDF|-|2|FR-63,112|
|M29|toolaah-ai-adapter|`toolaah-ai-adapter/`|`POST /v1/extract`, per-job chain, cloud permits 2 / local 1 (fail-fast `busy`), `mock` provider|-|7|FR-13,120; NFR-6|
|M30|toolaah-prompts|`prompts/`|job A-C v1 + golden sets|-|3|FR-13|
|M31|toolaah-wa-bridge|`toolaah-wa-bridge/`|GOWA webhook, queue, long-poll client; no local replay of party dests (re-fetch + choke)|-|4|FR-11,76,132,133; NFR-17|
|M32|toolaah-ui|`toolaah-ui/src/` (by screen dir)|generated API client only; notes list/view is U2.36; contacts/gate/products/held list is U2.45|M25|13 (W2: U2.36, U2.45)|FR-4,30,33,127,74,131-134 (ui-gap steps 1-16)|
|M33|toolaah-deploy|`deploy/`|compose, images, site config, pg init|-|4|NFR-11,13,15,20-23|
|M34|toolaah-ops|`ops/`|promote, WAL archive, model-check|M33|3|NFR-8,10|
|M35|toolaah-metrics|`crates/toolaah-metrics/`|latency, RSS, AI cost|M01|1|NFR-1,2,7,19|
|M36|toolaah-e2e|`tests/e2e/`, `toolaah-gowa-stub/`|golden WA replay, latency t0-t7, cross-OS; `compose.test.yml` is U0.9|all|3|NFR-1,2,4|
|M37|toolaah-core-bin|`crates/toolaah-core-bin/`|lib + thin main, `--config`, `--ingest`, `build.rs` registries|all|0 (W2: 3, U2.01-03)|NFR-5,19|
|M38|toolaah-notes|`crates/toolaah-notes/`|`NoteService` CN/DN issue, `-Rn` edit, cancel-burn; `SettleService` qty-cut settle; pure `calc` (delta v0.2, ADR-020)|M02,M04,M05,M07,M09,M14,M15,M20,M21,M22|0 (W2: U2.25-27)|FR-126,127,128; NFR-16,17,18|
Total: 38 modules + M00 (M38 = delta v0.27; v0.32 adds no module, `03-hld-delta-v032.md`, 0 W1 units); W1 = 110 units (~55k LOC). File lists per unit go into `tasks.md` (Nila, G4); same `[P1]` group never shares a file.

# LLD W2: M37 toolaah-core-bin, units U2.01-U2.03 (G4) v0.2, 27-11-26
Nila. Sources: 03-hld-waves W2, 03-hld-modules M37, 03-hld-deploy §2-3, 03-hld-test §4, 00-claim-state, 00-contracts-db-ledger §3-4, 01-budgets-*, `_reviews/indrajit-g4-lld-w2w3.md` (B1, M1-M5, m2, m4, m6, m8, m9), Lakshmana rulings 27 Nov. Files: `02-layout-w2w3.md` §2. Only crate that names concrete modules (ADR-012).

## 0 Crate shape (M5, m8)
`src/lib.rs` (mod list, U0.9) holds app, state, config, secrets, wire, workers; `src/main.rs` is thin: `fn main() -> ExitCode { toolaah_core_bin::run(std::env::args()) }`. Modes: serve (default) and `--ingest` (M28 child worker, stdin/stdout). Tests import the lib: `tests/wire_<res>.rs`, no dev-dep cycle with `toolaah-api`.
Registries are generated: `build.rs` (U0.9) scans `src/wire/*.rs` and `src/workers/*.rs` (sorted by `//! ORDER: nn`, then name) and writes `OUT_DIR` includes; `wire/mod.rs` and `workers/mod.rs` are `include!` stubs, never edited. A wire file exports `pub fn wire(b: &mut StateBuilder, d: &Deps)`; a worker file exports `pub fn spawn(s: &AppState, sd: Shutdown) -> JoinHandle<()>`. A new file needs no shared edit.

## 1 U2.01 main / DI / startup (`main.rs app.rs state.rs`, `tests/common/mod.rs`, `tests/startup.rs`)
Runtime: tokio multi-thread (workers = min(cores, 8), 03-hld §4) with the **default blocking pool** (M4): static files, DNS and TLS helpers keep it. CPU work uses two `Semaphore(1)` in `AppState.cpu` around `spawn_blocking`: `solver` (M11, reserved) and `render` (M15 render + M28 parse requests). Acquire timeout per op -> 3004 BUSY; never an unbounded queue.
Startup (each step fails fast, exit code; no partial serve):
1. `config::load(--config)` -> exit 2 on schema error. No env read (ADR-014).
2. `secrets::load` -> exit 3 if a file is missing or empty.
3. `SystemClock` built here only (03-hld-test §4); `FakeClock` if role `test` + feature `test-clock`.
4. `Db::connect`: pool 16 = writes 8 / reads 6 / outbox+sweep 2 (F12) **plus one dedicated non-pool ack connection** under role `toolaah_mon` (`pg_monitor`; migration `0110_role_mon.sql`, U2.14), `statement_timeout=0` (M3). DB down > 30 s -> exit 5.
5. Unclean-restart check (ADR-018): primary starts `default_transaction_read_only=on`; `/readyz` 503 `fenced` until WAL end LSN >= the highest standby flush LSN; writes return 3001.
6. `Settings` snapshot (M04 `ArcSwap`).
7. `wire::wire_all`: every `wire/<res>.rs` sets its ports. `build()`: role `prod` and any port unset or mock -> exit 4; role `test` may keep mocks.
8. Startup ack rows: L0 = `pg_current_wal_lsn()`; rows from before the restart wait until `flush_lsn >= L0` on enough listed standbys for `db.sync_mode` (0/1/2; ADR-018). New commits do not use the gate (M2).
9. `workers::spawn_all`. 10. Bind axum `LoadShed -> ConcurrencyLimit(64) -> Timeout(route class)`. `/readyz` 200 only if DB ok, quorum cache fresh (<= 1 s), `vps` streaming and flush lag <= 50 ms, not fenced, workers alive; else 3001 QUORUM_LOST (HTTP 503). Outage table: 02-w2-standby §6 (flap, recovery, in-flight COMMIT -> 3006 HELD).
**Ack rule (M2, Lakshmana 27 Nov):** a UI 200 or outbox delivery is released at COMMIT return. With `synchronous_commit=on`, `statement_timeout=0` for `toolaah_app` and `toolaah_mon`, and no cancel ever sent (F3), a returned COMMIT proves flush on `synchronous_standby_names`. CI lint bans `statement_timeout`, `pg_cancel_backend`, `pg_terminate_backend` in core. Only UNKNOWN and pre-restart rows use `AckGate::wait(lsn)`.
`AppState`: one `Arc<dyn Port>` per port, `clock`, `db`, `cpu`, `ack: Arc<AckGate>`, `sse: Arc<SseHub>`. Built once, read-only except atomics.
Shutdown (SIGTERM, m2): stop accept -> cancel AI/parse tasks (never a task inside COMMIT, F3) -> drain HTTP <= 10 s -> await detached COMMITs <= 20 s -> `Idem::release_own(pairs)` -> exit 0. **A27 (approved 07:46; this form only; CR before W2 freeze):** shutdown path only — no per-request field, branch, alloc, lock or in-flight registry. Pairs = `(key, attempt_id)` from JoinSet results of the cancelled claim tasks (cap 64), reusing the task-cancel handler. One batched stmt, `lock_timeout 1 s`: `UPDATE msg_claim m SET lease_until=now() FROM unnest($keys,$ids) t(k,a) WHERE m.key=t.k AND m.attempt_id=t.a AND m.state='IN_PROGRESS'` (a row held by a detached COMMIT is skipped, not waited on). Runs after the COMMIT wait, inside the 40 s grace (10+20+~1 < 40). Tests: SQL fence regression `tests/shutdown.rs` (U2.01); model-check “release then take-over, old attempt cannot commit” (U2.19). **`stop_grace_period: 40s`** (A18, U2.14).

## 2 U2.02 workers (`workers/*.rs` except `mod.rs`)
|worker|trigger|DB class|conc.|contract|
|---|---|---|---|---|
|`sweeper`|`interval(10 s)`, Skip|outbox+sweep, `lock_timeout 1s`|1|`Idem::sweep()` on partial index; FAILED note if attempts >= 3|
|`outbox`|`Notify` (`enable()` first, F11) or `sleep_until(min due_at)`|outbox+sweep|1, batch 32 `SKIP LOCKED`|kinds render, vault_deliver, sheet_mirror, digest, reminder; **holds no connection while calling ports** (render/SMTP/Sheets); backoff 1 s x2 to 5 min, DEAD after 10|
|`holding`|outbox kind `holding`|outbox+sweep|1|unlocked -> `msg_claim FOR SHARE` -> outbox; IN_PROGRESS only (F19, N1)|
|`reallot`|outbox kind `reallot`|writes|1, solver permit|**coalesce per trade, latest version wins** (m9); M12; sets `reallot_state=DONE`, `SseHub::publish`|
|`sse_hub`|publish|none|cap 32|`mpsc(8)` `try_send`; full -> drop, client replays with `Last-Event-ID`; heartbeat 15 s; retry 2000|
|`scheduler`|`Clock::sleep_until`|writes|1|21:00 digest, 30 min reminders, nightly recon, asset GC 24 h (A10)|
|`ack_gate`|poll 500 ms; 100 ms while an UNKNOWN/startup row waits|**dedicated mon conn**|1|reads `pg_stat_replication` for `db.sync_standbys`; needed = 1 for shipped `vps` (0 if `async`; 0 for `single_node`, the explicit PC-only opt-in with no standby, CR-205; `any1`/`any2` reserved for later); mode and names come from `AppState` (`StateBuilder::set_sync`); stale -> 3001 `QUORUM_LOST` 503 + M35 alert, never degrade to async or `single_node`.|
|`ingest`|M28 request|none|1 warm child|supervises `core-bin --ingest` (stdin/stdout, m6); kill at 3 s; respawn at once; fallback AI `doc_extract` (A29)|
Rules: no idle connection held; loops check shutdown between batches; a panicking worker restarts 1 s..30 s and `/readyz` is 503 until one clean tick; no arena across `.await` (F13). A29 (approved): M28 owns `serve_stdio()`; any W1 in-process API = defect `defects/D-nnn.md` to M28 owner.

## 3 U2.03 config + secrets (`config.rs secrets.rs`)
`SiteConfig` = `site.schema.json`, `deny_unknown_fields`: `role`, `site`, `http`, `db{url, password_file, mon_password_file, pool{8,6,2}, lock_timeout_ms:1000, sync_standbys:[vps], sync_mode}`, `ai_adapter{url}`, `tailnet`, `limits{concurrency:64, body_bytes:524288, file_bytes:10485760, chunk_bytes:65536}`, `paths`. **`db.sync_mode` (M1, A26 FINAL):** required enum `async|vps|any1|any2|single_node`; no default — unset -> exit 2. Shipped `site.toml` is `vps` (`FIRST 1 (vps)`). `single_node` (CR-205) is the explicit PC-only opt-in (`deploy/site/pc-single/site.toml`): 0 standbys, so `PgDb` skips the quorum pre-check (`DbConfig.standbys_needed = 0`) and the ack gate needs none; `vps` never falls back to it. `any1`/`any2` reserved for later. pg-init renders names (02-w2-standby §2). `Secret` prints `***`; files trimmed, non-empty; `std::env::var*` banned (ADR-014). Startup errors exit 2/3/4/5 naming the key.

## 4 Budgets (inside M37 80 MB base; W2 adds 0 MB to 665 MB)
|id|op measured|p50|p99|p99.9|mem|basis|
|---|---|---|---|---|---|---|
|U2.01|startup -> `/readyz` 200|2 s|5 s|10 s|80 MB base|01-budgets-edge M37|
|U2.01|port call `Arc<dyn>` + boxed future|60 ns|200 ns|1 µs|1 alloc ~48 B|m4: `async_trait` boxing, I/O layer only (A28)|
|U2.01|graceful stop|3 s|12 s|30 s|0|10 s drain + 20 s COMMIT wait, grace 40 s|
|U2.02|sweeper tick / quorum read|5 ms / 0.5 ms|30 ms / 3 ms|100 ms / 20 ms|M03 4 MB / 1 KB|M03 row; one `pg_stat_replication` read|
|U2.02|outbox wake t5->t6 / SSE fan-out|2 ms / 5 ms|50 / 50 ms|100 / 200 ms|M21 8 MB / M26 64 MB|M21, M26 rows|
|U2.02|re-allot after COMMIT|200 ms|1.3 s|3 s|M12 8 MB|M12 row; burst of 5 edits p95 <= 1.5 s (U3.13)|
|U2.02|ingest: warm child request|80 ms|800 ms|3 s kill|M28 48 MB (cgroup)|01-budgets-pure M28|
|U2.03|load site.toml|2 ms|10 ms|30 ms|< 1 MB|toml < 8 KB, once|
Benches: `bench_core_bin_startup`, `bench_core_bin_quorum`. RSS: M35 every 10 s, alarm 850 MB.

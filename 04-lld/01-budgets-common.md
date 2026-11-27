# LLD W1: budget rules common to all modules v0.3, 27-11-26
Nila. Sources: NFR-1/2/19, `03-hld.md` §5, `03-hld-deploy.md`, ADR-013/015/016/017/018, G4 F8, F10, F12, F13 (`indrajit-g4-lld-w0w1.md`, `indrajit-g4-lld.md`), G3 R2b + Lakshmana 27 Nov. Tables: `01-budgets-core.md`, `-pure.md`, `-edge.md`. Hops: `00-walkthrough.md`. Benchmarks: `00-bench-hooks.md`.

## 1 Stack (HLD/ADR followed; conflicts noted)
- Rust stable, edition 2024, tokio + axum + sqlx (ADR-003/013). Brief allowed C++23; ADR-013 chose Rust.
- Node (wa-bridge, Claude CLI in ai-adapter), GOWA (Go), React UI are fixed edges (NFR-5). "No managed runtime" holds for the core and ai-adapter processes.
- "No heap on the hot path": met in pure loops (M07, M08, M11, M23); I/O layer (axum, serde, sqlx) allocates, bounded by the caps below. Accepted by Indrajit (G4 review).

## 2 Core memory (NFR-19: RSS <= 1 GB)
- Module budgets sum to **665 MB** (M28 now 48 MB); headroom 359 MB; alarm 850 MB (M35).
- Caps: body 512 KB; file 10 MB streamed; outbox batch 32.
- **Edge (F10):** `LoadShed -> ConcurrencyLimit(64)`; overflow = 503 `BUSY` + `retry_after_ms`.
- **DB pool 16 (F12, R2-3):** writes 8 (acquire timeout 1 s; **claim txns <= 250 ms** -> 503 `BUSY`, bridge retries the same key), reads 6 (2 s), outbox/sweeper 2 (acquire 5 s, **`lock_timeout` 1 s** on those statements), **plus one dedicated non-pool connection for the ack gate / quorum probe under `toolaah_mon`** (M3); outbox dispatch holds no connection while calling ports. Long-poll holds no connection. No LISTEN connection in v1 (in-process Notify only; add 1 if a 2nd core appears).
- **CPU offload (M4):** default tokio blocking pool (static files, DNS, TLS keep it). Two `Semaphore(1)` around `spawn_blocking`: `solver` (M11, reserved) and `render` (M15 render + M28 parse requests). M28 runs in a child process (`core-bin --ingest`, one warm worker), killed at 3 s (m6, F15).
- **Arenas (F13):** `bumpalo::Bump` 64 KB from a pool of 64, used **only inside synchronous scopes** (pure calls) and returned before any `.await`; never held across an await (Bump is `!Sync`, would make the future `!Send` and drain the pool). Async task state = fixed structs. ASSUME `bumpalo`, `arrayvec`, `smallvec` in W0 `Cargo.lock` (CR + licence).

## 3 Concurrency rules
- One tokio multi-thread runtime, workers = cores max 8. Queues: bounded `tokio::sync::mpsc`; full = `BUSY`.
- Own atomics only: counters `fetch_add(Relaxed)` (M35); `ArcSwap` config (load Acquire / store Release, M04); M29 breaker (edge file); M11 cancel flag.
- Never hold a txn or pool connection across AI, render, solver, network or blob write. No work > 10 ms under `ledger_head`.
- **Total lock order (F8, ADR-017 :16):** msg_claim -> trade -> receipt -> bar -> allocation -> excess_entry -> doc -> doc_version -> series -> settlement -> note -> note_number -> ask -> outbox -> party -> setting -> ledger_head; same-table rows `ORDER BY id`; outbox workers hold no outbox lock while locking an earlier table (N1, U0.13); `lock_timeout` = remaining deadline; CI order test (db-ledger §3).
- `synchronous_commit=on` (ADR-018); COMMIT is never cancelled (db-ledger §3).

## 4 Error model
`Result<T, E>`; codes `00-error-codes.md`. Pure crates: Copy enums, no heap. No `unwrap`/`panic` (clippy deny). Every Err = 0 writes.

## 5 Tables
Latency = main op, measured by M35 at the named clock point, warm. p50/p99/p99.9 are LLD targets (PRD tails TBD-G4); basis column = one-line source; benchmark per `00-bench-hooks.md` §1. F18: 03-hld-deploy §3 (HLD R2c), built in U2.14/U2.15.

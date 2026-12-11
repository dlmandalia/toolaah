# 04-lld index: toolaah G4 (waves 0-3) v0.10, 27-11-26
Owner Nila. Inputs: 03-hld*.md (G3 PASS, R2b), ADR-012..019, PRD v0.20, BRD v0.11, 07-test-plan, gates.md, trace.csv. Reviews: `_reviews/indrajit-g3-hld.md`, `indrajit-g4-lld*.md` (W0-W3 PASS), `indrajit-g3-delta-v027.md` (PASS 18:37). Rulings: **G3 R2b + Lakshmana 27 Nov**.

## Files
00-contracts-api, 00-claim-state, 00-contracts-db-domain, 00-contracts-db-ledger, 00-error-codes (21 codes), 00-walkthrough, 00-bench-hooks, 01-budgets-common, 01-budgets-core / -pure / -edge (37 module rows, p50/p99/p99.9 + memory).
W2+W3 (03-hld-waves v0.3): **02-layout-w2w3** (base W2 23, U2.23 held; U3.01-21), **02-shared-files**, 02-w2-*.md, 03-w3. **v0.27+v0.32+v0.38:** `05-delta-v027-*.md`, `06-delta-v032-*.md`, `07-delta-v038-confirm.md` (W2 44 = 23+U2.25-45; W3 +U3.22-26; INDEX 201). W2/W3 add 0 MB to core 665 MB.
**U2.00 split (Lakshmana 04-12):** `12-delta-u2-00-split.md` (U2.00p, U2.00a-j per-module Postgres jobs, U2.00z integrator).

## G4 R1 + R2 fix log (W0+W1; finding -> file §)
F1 claim state, lease, CAS, sweeper -> claim-state; M03, M24 · F2 window, local deadline -> claim-state §1; api §3 · F3 never cancel COMMIT -> ledger §3; 3006 · F4 `synchronous_commit=on` -> ledger §3 · F5 paced <= 64 KB chunks + COMPLETE -> db-domain §4 · F6 caps s1 3 s / s2 rest >= 1 s -> api §3 · F7 UI save 240 ms, `reallot_state` -> walkthrough §4; api §4 · F8 lock order -> ledger §3 · F9 relative X-Elapsed/X-Budget -> api §1 · F10 LoadShed -> common §2 · F11 Notify only -> ledger §4 · F12 pool 8/6/2 -> common §2 · F13 arenas sync-only · F14 partial indexes, backoff -> ledger §1 · F15 closed: Rust PDF crate, no pdftotext/poppler; fail -> AI `doc_extract` -> M28 · F16 n >= 1,000 for p99 -> bench-hooks §2 · F17 burst test · F18 closed: tailscaled Windows service, 03-hld-deploy §3 (HLD R2c) · F19 holding `FOR SHARE` -> claim-state §3 · N1 cloud 2 / local 1 -> api §3 · R2-1 take-over now + 57.85 s; cancel checks `attempt_id` · R2-3 claim acquire <= 250 ms; `lock_timeout` 1 s

## G4 W2+W3 fix log (Indrajit w2w3 R1+R2; Lakshmana 27 Nov)
B1 Linux PG16 only; U2.15 gated on nested virt + **G-VPS**. M1 `db.sync_mode = vps` FINAL (Lakshmana 07:51, relays Dipen 07:50); `FIRST 1 (vps)`; `any1`/`any2` reserved for later. **U2.23 held by Lakshmana.** M2 ack at COMMIT return. M3 `toolaah_mon` dedicated conn. M4 default blocking pool + 2 Semaphores. M5 lib + thin main; wire tests in core-bin. m1-m9 as before. U2.24 B2; U3.21 restore; U3.02 a/b/c; U3.12 a-d; U2.18 `ops/bench/common/**`; compose.test.yml = U0.9; U1.104 -> U3.10.
R2-2/A27: `(key, attempt_id)` batched unnest, cap 64, after COMMIT wait -> core-bin §1; ops §4. R2-3 `max_slot_wal_keep_size=20GB` + lag alert -> standby §1-2. R2-4 primary H-FSYNC -> bench-hooks §3; extra-host H-FSYNC **HELD**. R2-5 C1/C3: normal `vps` + VPS-outage 3001 block test -> U3.11/13.
- **R3 (Lakshmana 07:51, relays Dipen 07:50):** standby is VPS only; `db.sync_mode = vps` FINAL; U2.23 held; A30/A31/U3.15 extra-host H-FSYNC HELD; G-VPS pre-build gate on U2.14/15; VPS/link out -> 3001 QUORUM_LOST (HTTP 503), no degrade; save hop rechecked at RTT 40 (still 240 / head hold 60).
- **R3 Indrajit FAIL (1M/2m), fixed:** R3-1 outage table standby §6 (core-bin ref); R3-2 commit-wait flag > 50 ms; R3-3 ledger §5 VPS down -> 3001.
- **G3-delta v0.27 (PASS 18:37):** C-1 head = 2 RTs within 3-RT/5 ms, U3.24 measures; C-2 F6 CAS old ask OPEN->EXPIRED; B1 numbering BLOCKED; B6 CLOSED (ISSUED|SUPERSEDED|CANCELLED, no DRAFT); M38 no M08.

## G7 conditions (from G4 PASS; not G4 blockers)
- C1 F5: UI save p99 <= 300 ms during a 10 MB upload, two configs (normal `vps`; VPS-outage 3001 block test, plus recovery and in-flight COMMIT -> 3006 HELD); else chunks 32 KB / wider gap.
- C2 F16: p50/p95 n >= 200; p99 n >= 1,000 or labelled indicative; per-host monotonic stamps.
- C3 F17: burst 20 parallel writes + 1 re-allot, save p99 <= 500 ms; same two configs as C1.
- C4 AI burst of 4 msgs: replies < 60 s, holding at 45 s.
- C6 / **G-VPS** (pre-build, U2.14/15): same-city direct VPS RTT p99 <= 40 ms and fsync p99 <= 10 ms under load, no DERP.
- C5 H-CLI / H-QWEN (p95 <= 10 s) / H-TS (direct, RTT p99 <= 40 ms) / H-FSYNC (power-pull n >= 10 on the primary) / H-WSL — `00-bench-hooks.md` §3. Extra-host H-FSYNC: **HELD**.

HLD alignment: Vishwakarma. C1-C6 = U3.11-15; U3.24 = settle F3/C-1. Cap 8 KB.

## Open ASSUMEs
A1 15 added error codes. A2 wire fields X-Elapsed-Ms, X-Budget-Ms, cloud_window_ms, local_deadline_ms, attempt_id, reallot_state; SSE cap 32 streams. A3 tails are LLD targets. A4 concurrency 64, bridge in-flight 16. A5 bumpalo/arrayvec/smallvec + pdf-extract/lopdf + criterion/dhat/async-trait (W0 lock via U0.9; no licence escalation). A6 <= 20k aliases. A7 render 128 MB. A10 asset GC 24 h. A11 `_e4` USD/FX. A12 send/Sheets/SMTP tails, UI heap 150 MB. A14 `deadlock_timeout` 100 ms. A15 closed: SSE `reallot` push is primary; `GET /trades/{id}` poll is fallback (Lakshmana 27 Nov). Closed: A8, A9, A13.
W2/W3: A16 `ops/model-check` own workspace, root `exclude`. A17 U0.9 created the core-bin stubs incl. `build.rs`. A18 core `stop_grace_period` 40 s. A19 route classes save 1.5 s / read 5 s / file 60 s / long 30 s / wa_in 1 s / poll 30 s. A20 HTTP client locked. A21 compose cold up 60/180/300 s. A22 VPS `shared_buffers` 1 GB. A23 CI window 10:00-19:00 IST off, enforced in workflow. A24 latency wall time permit-bound. A25 U3.12b writes `cost.json`; <= $20 proceed, else flag Lakshmana. A26 **FINAL (Lakshmana 07:51, relays Dipen 07:50):** shipped `site.toml` sets `db.sync_mode = vps` (`FIRST 1 (vps)`). Enum `async` (RPO > 0) | `vps` | `any1`/`any2` reserved for later; unset -> refuse start; never self-degrade. VPS or link out -> 3001 `QUORUM_LOST` 503. A27 **approved** (Lakshmana 07:46): additive `Idem::release_own`, owner-checked, idempotent (shutdown-only form, core-bin §1). A28 `async-trait` in W0 lock. A29 **approved:** M28 owns `serve_stdio()`; any in-process API in U1.71/72 = defect D-nnn to M28 owner. A30, A31: **HELD** (not deleted, ruling 07:51). A32 B2 full <= 90 min at 20 Mbps. A33 **approved:** `ops/restart-check.*` has one writer, U2.14; U3.10 only consumes it (no takes_over).
Q1-Q5 resolved (27 Nov): holdout-writer for `tests/e2e`+`golden`; e2e member via U0.9; `D-nnn.md`+`-fix.md`; ruling #11 stands; A25.

## Trace rows for Lakshmana (lld_ref | budget)
- NFR-1 | 00-walkthrough §3; 00-claim-state §1; M24,M29,M31 | 202 async; cloud window ~5.45 s; code p95 2.55 s; cloud p95 8 s / p99 12 s / p99.9 20 s; local = window + 12 s (<= t0+17.85 s); worst ~21 s; hold 45 s; cancel 57.85 s (re-run: take-over + 57.85 s); max 60 s (recovery may exceed; holding covers)
- NFR-2 | 00-walkthrough §4; api §4; M09,M12,M26,M32 | save p50 80/p95 240 (cap 300; rechecked at RTT 40 + fsync 10 = 50 ms commit wait, still 240; head hold p99 60)/p99 300/p99.9 800 ms; re-allot p95 hop sum ~680 ms (HLD figure ~700; cap 1.5 s, hard 3 s); SSE fan-out p50 5/p95 30/p99 50/p99.9 200 ms; dashboard p95 1 s
- FR-13, FR-120 | api §3; M29 | cloud window ~5.45 s; chain luna -> Haiku -> Qwen -> ask (PRD v0.22); s1 <= 3 s, s2 = rest >= 1 s; local min(12 s, task_deadline-now-2.15 s); cloud permits 2, local 1
- NFR-8 | ledger §3 | `synchronous_commit=on` (ADR-018); COMMIT never cancelled; UNKNOWN -> HELD; ack at COMMIT return; gate only UNKNOWN/startup (M2)
- NFR-17, FR-11, FR-76 | 00-claim-state; ledger §1,§4 | lease t0+62.85 s (take-over: now+62.85 s); cancel 57.85 s, handler checks attempt_id (R2-1); sweeper 10 s; claim acquire <= 250 ms (R2-3); holding 45 s
- NFR-16, NFR-24 | ledger §3; db-domain §3 | total lock order; `allocation_bar_live_uq`
- NFR-18 | db-domain §4; ledger §3 | paced <= 64 KB chunk txns + COMPLETE; head hold p99 <= 60 ms
- NFR-19 | common §2 | 665 MB of 1 GB, alarm 850 MB; arenas sync-only
- NFR-25 | db-domain §3 | `trade_dup_key_uq`
- FR-63 | M28 | Rust PDF crate in ingest worker; p50 80 ms / p99 800 ms / p99.9 3 s; 48 MB; fail -> AI `doc_extract`
- FR-18, FR-22 | M11, M12 | solve p99 600 ms, cap 1 s; re-allot p99 1.3 s
- Unchanged from v0.2 (see module rows): FR-1/2/67/95, FR-5/75, FR-10, FR-15, FR-26/47/99/123, FR-45/58, FR-61/110, FR-86, FR-106.

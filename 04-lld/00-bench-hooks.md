# LLD: benchmarks, G7 method and shadow/PC test hooks v0.1, 27-11-26
Nila. Source: G4 F16, F17, F18 (`indrajit-g4-lld-w0w1.md`, `indrajit-g4-lld.md`), G3 R1 majors, Lakshmana ruling 27 Nov (open items = tests, not LLD blockers), skill `lld-budget` (every number names its benchmark).

## 1 Benchmark naming
Every budget row is verified by `bench_<module>_<op>` (crate `benches/`, criterion for pure ops) or `e2e_<path>` (M36 replay). Example: M11 `bench_alloc_engine_solve_100`, M07 `bench_pricing_spot`, M03 `e2e_wa_claim`. Platform: primary PC spec (HLD deploy §4), Linux and Windows PC. Pure ops n >= 1,000, warm.

## 2 G7 method (F16)
- M36 golden replay, per path: code, cloud AI, local AI, file, UI save, re-allot, dashboard. p50 and p95 need n >= 200; **p99 needs n >= 1,000 or is labelled "indicative"**; p99.9 from shadow only. Nearest-rank.
- Per-host monotonic stamps; hop durations computed per host; cross-host hops (t1->t2, t6->t7) reported as two parts; e2e t0->t7 on the bridge clock. Skew alarm > 200 ms.
- **Burst test (F17):** 20 parallel writes + 1 re-allot; UI save p99 <= 500 ms (write cap ~15-20/s).
- **Upload test (F5, ADR-016):** UI save p99 <= 300 ms during a 10 MB asset upload (paced 64 KB chunks), **two configs (R2-5):** (1) normal `sync_mode=vps`; (2) **VPS outage -> 3001 QUORUM_LOST (HTTP 503) block test**, plus recovery (writes + `/readyz` 200 only after streaming + flush caught up) and in-flight COMMIT -> 3006 HELD. Commit-wait (VPS RTT+fsync) > 50 ms -> flag Lakshmana. **G-VPS:** same-city direct VPS RTT p99 <= 40 ms and fsync p99 <= 10 ms under load, before U2.14/U2.15 merge.
- **AI burst (N1):** 4 AI messages at once: cloud permits 2, Qwen 1, fail-fast `busy`; replies < 60 s, holding at 45 s.

## 3 Shadow / PC test hooks (not LLD blockers; Lakshmana ruling 27 Nov)
- **H-CLI (G3 R1 major 4):** bench n >= 100 per provider, p95, before G7; per-job chain in Settings; Dipen may put `openai_api` first for `wa_intent` (FR-13).
- **H-QWEN (R1 major 5):** real PC, n >= 100, p95 <= 10 s; threads = physical cores - 2; warm-up + mlock at boot; else GPU or 1.7B (Dipen).
- **H-TS (R1 major 6):** `tailscale ping` direct to the VPS standby and wa-vm; UDP 41641 open; alert on DERP; RTT p99 <= 40 ms (03-hld-test §6) and VPS WAL fsync p99 <= 10 ms, under load and a 10 MB upload, on Linux and on the Windows PC.
- **F18 / H-TSNET:** Windows tailscaled service note is in 03-hld-deploy §3 (HLD R2c, Vishwakarma); built by U2.14/U2.15 (02-w2-standby).
- **H-FSYNC (R1 major 7, ADR-018, R2-4):** power-pull on the primary PC (n >= 10, 0 acked txns missing) or a qualified NVMe list. Unclean restart rule in model-check. **HELD (not deleted, ruling 07:51):** the extra-host H-FSYNC (U3.15).
- **H-WSL:** `.wslconfig memory >= 20 GB`; sleep off (clock drift).

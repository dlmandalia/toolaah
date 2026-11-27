# toolaah HLD part: deploy, config, hardware (G3) v0.6, 27-11-26
Part of `03-hld.md`. Refs: ADR-002, ADR-006, ADR-008, ADR-014, ADR-018; NFR-1,8,10,11,13,15,19..23.

## 1 Compose (ADR-008, NFR-11)
One `deploy/compose.yaml`, Compose project `name: toolaah`, profiles per site; all images `toolaah-*`; images pinned `@sha256:` (NFR-20); CI rejects a tag-only ref.
|service|profile|image|volume|healthcheck (NFR-21)|mem limit|
|---|---|---|---|---|---|
|toolaah-postgres|primary, standby|`toolaah-postgres` (postgres:16 + `toolaah-pg-init`)|`pgdata`|`pg_isready` + role check|4 GB|
|toolaah-core|primary|`toolaah-core` (distroless, static Rust)|none (stateless)|`GET /readyz` (DB + quorum)|1 GB (NFR-19)|
|toolaah-ai-adapter|primary|`toolaah-ai-adapter` (Rust + codex + claude CLIs)|`ai-cli-home` (CLI caches)|`GET /healthz`|1.5 GB|
|toolaah-qwen|primary, local-ai|`toolaah-qwen` (llama.cpp server by digest)|`models`|`GET /health`|6 GB|
|toolaah-backup|primary|`toolaah-postgres` (`pg_receivewal` + nightly `pg_dump`)|`walarchive`|last WAL age < 5 min|256 MB|
|toolaah-wa-bridge|wa|`toolaah-wa-bridge` (Node LTS)|`waqueue`|`GET /healthz` + queue writable|256 MB|
Data on named volumes only (NFR-15). Windows: Docker Desktop WSL2, volumes on WSL ext4, never `/mnt/c`. Restart `unless-stopped`; Docker auto-start on boot; sleep off (also avoids WSL clock drift on resume).
**WSL2 memory (Indrajit #14):** Docker Desktop caps WSL2 at 50% of RAM by default; limits above total ~12.8 GB plus page cache, so set `%UserProfile%\.wslconfig` `memory=20GB` (min) and `swap=0` on the 32 GB PC. G7 checks the value.

## 2 Config and secrets with NO env vars (NFR-13, NFR-23, ADR-014)
- **Compose has no `environment:` or `env_file:` keys.** CI lint fails on either; G7 scans `docker inspect` for non-base env.
- **Site config**: `/etc/toolaah/site.toml` bind-mounted read-only; each binary takes `--config /etc/toolaah/site.toml` via Compose `command:`. Holds role (primary|standby|wa), site name, Tailscale host names, ports, paths, replica slot names, log level. Schema: `contracts/schemas/site.schema.json`.
- **Business settings**: DB `setting` rows, versioned by events (units, tolerance, AI order, reminder min, seeds, vaults, templates).
- **Secrets**: per-site files under `secrets/` on the host (mode 600, not in git), mounted with Compose `secrets:` at `/run/secrets/<name>`: `pg_app_password`, `pg_repl_password`, `pg_superuser_password`, `core_bridge_token`, `openai_key`, `codex_auth.json`, `claude_credentials.json`, `sheets_sa.json`, `smtp_password`. Binaries read the path named in site.toml.
- **Postgres without env**: `toolaah-pg-init` entrypoint reads `/run/secrets/pg_superuser_password`, runs `initdb`/`pg_basebackup` (standby), writes nothing secret to the volume except the hashed role password. `postgresql.conf`, `pg_hba.conf` mounted from `deploy/site/<site>/`. Role `toolaah_mon` (`pg_monitor`, `statement_timeout=0` also for `toolaah_app`; `contracts/sql/0110_role_mon.sql`, U2.14). Core opens **one dedicated non-pool connection** as `toolaah_mon` for the ack gate / quorum probe (M3). `synchronous_standby_names` is rendered by pg-init from site.toml `db.sync_mode` (shipped `vps` = `FIRST 1 (vps)`; reserved `any1`/`any2`; no env, ADR-014). `max_slot_wal_keep_size = 20 GB` on the primary. M35 alerts if idle replication lag >= **1 MB** or `sync_state` not in (`sync`,`quorum`) (LLD `02-w2-standby.md` §2).
- **Access (Lakshmana 27-Nov):** v1 has no login and no public exposure. The UI and core API are tailnet (Tailscale) only; **cloudflared is off**. Tailscale is a host service with its own config file (not Compose; no env vars in our services).

## 3 Topology and replicas (ADR-002, ADR-006, NFR-8, NFR-10, NFR-22)
- Primary: Dipen's PC (C1, C2, C3, C4). **One** Linux PG16 sync standby (C1s) on the **VPS** (Win Server 2022; not an Oracle VM) — also the pgBackRest source. `db.sync_mode = vps` from `site.toml` (shipped; renders `synchronous_standby_names = 'FIRST 1 (vps)'`; reserved `any1`/`any2`; no env, ADR-014). `synchronous_commit = on` (ADR-018). Never async. If the VPS or its link is down => writes **503 / 3001 `QUORUM_LOST`**; in-flight COMMIT => **503 / 3006 HELD**; wa-bridge holds and replies <60 s (FR-76). No degrade to async (RPO=0).
- **Standby is Linux only.** The primary is Linux (container). A native Windows PG16 standby is **dropped**: Linux primary → Windows physical standby is unsupported (collation / binary compat). VPS: Docker Engine **inside WSL2** if nested virt (Docker Desktop is not supported on Windows Server); data on WSL ext4, never NTFS. If no nested virt: a **separate Linux host** (cost → Dipen; **PENDING**). Must not block the build.
- VPS facts (Dipen 07:10): 8 cores, 8 GB RAM, 100 GB disk, full admin RDP; provider has **no** backups. **PENDING:** VPS city, nested virt, Linux-host cost, SSD type, provider.
- Failover (RTO 30 min, manual): fence old primary, `pg_ctl promote` on the VPS standby, edit site.toml, bring core up. Script `ops/promote.(sh|ps1)`; monthly drill.
- **Unclean primary restart (Indrajit #10, ADR-018):** after a crash or power loss the primary starts with writes blocked (`default_transaction_read_only=on`, core `/readyz` = fenced). It resumes writes only if its WAL end LSN >= max reachable standby `flush_lsn`; otherwise promote that standby and `pg_rewind` the old primary. Script `ops/restart-check.(sh|ps1)`.
- **Disk flush honesty (Windows/WSL2):** fsync goes ext4 -> vhdx -> Hyper-V -> NVMe. Before go-live: a power-pull test on the real PC (n >= 10 pulls during load, 0 acked txns lost vs standby), or an NVMe model from a qualified list (PLP or honest FUA). epoll is used on both OSes (Linux containers), no IOCP.
- **Tailscale (F18):** `tailscaled` as a **Windows service**, start at boot, on the primary PC and the VPS (Linux-host fallback: systemd). Compose/WSL do not run tailscaled and have no tailnet env keys; they use the **host tailnet** (WSL2 mirrored networking, not WSL NAT). WireGuard MTU 1280, overhead ~1 ms. M35 alerts on DERP.
- **Pre-build / G7 hard gate (NFR-18):** same-city direct VPS RTT p99 <= **40 ms**, VPS fsync p99 <= **10 ms** under load, Tailscale path **direct** (no DERP). Evidence in 03-hld-test.md.
- **Offsite backup (3rd copy):** WAL archive + **weekly full + daily incremental** taken **from the VPS** (rationale: ADR-008), encrypted, to B2. Provider has no backups. Async/PITR only; RPO=0 is the VPS sync standby. Retention, cost, restore drill: ADR-008.

## 4 Minimum hardware
|host|CPU|RAM|disk|why|
|---|---|---|---|---|
|Primary PC|8 physical cores x86-64, AVX2 (2019+)|32 GB (16 GB if Qwen moved off)|NVMe SSD, >= 250 GB free on WSL ext4|Qwen 4B Q4 within its 12 s step (NFR-1, FR-120; Indrajit #8): compact wire schema keys so output <= 80 tokens, `n_predict=128`; threads = physical cores - 2; prompt-prefix cache on the fixed header (~300 new tokens prefill, ~2-3 s) + <= 80 tokens at 12-15 tok/s with grammar (~6 s); `--mlock` and a warm-up call at boot (no mmap cold load). Core 1 GB, postgres 4 GB, ai CLIs 1.5 GB, Windows+WSL2 ~8 GB. UPS required.|
|VPS standby (Win Server 2022)|8 cores|8 GB|100 GB (SSD type PENDING)|Linux PG in WSL2 if nested virt; else separate Linux host (cost PENDING). Sole sync + pgBackRest source. 100 GB cap: ADR-008. Pre-build RTT/fsync/direct (NFR-18).|
|wa-vm (existing)|1 vCPU|1 GB|10 GB|wa-bridge ~150 MB + GOWA; durable queue <= 1 GB.|
Disk estimate (A): events 2 KB x 5,000/day ~ 4 GB/yr; docs 200 KB x 100/day ~ 7 GB/yr; model 3 GB; images 6 GB: 5-year data fits the PC 250 GB, which also holds `max_slot_wal_keep_size = 20 GB`. VPS **100 GB + 20 GB WAL cap accepted**: OS+tools <= 25 GB + data 55 GB (yr 5) + 20 GB WAL = **100 GB, 0% headroom at year 5**. Holds through year 3 (78 GB used, 22% free); tight at year 4 (89 GB, 11%). Alert if free < 25 GB. Year-3 disk resize review (no cost change now). Detail: ADR-008. Network: primary >= 20 Mbps up. Pre-build (NFR-18): same-city direct VPS RTT p99 <= 40 ms, fsync p99 <= 10 ms under load, no DERP. **G4 bench gate:** Qwen p95 <= 10 s at n >= 100 on the real PC; else add a GPU (>= 8 GB VRAM) or use Qwen 1.7B for `wa_intent` (Dipen decides).

## 5 Ops evidence (G4/G7)
- `ops/model-check/` stateright 0.31.0: write, replica down, quorum, fence+promote, no async degrade (ADR-006); plus the NFR-25 dup_key race (Indrajit #3), claim lease/attempt_id re-run incl. expiry, sweeper and panic (#2, R2 #2) and unclean primary restart vs standby LSN (#10). Each model ships a broken variant that must fail.
- G4 bench: UI-save p99 during a 10 MB asset upload (paced 64 KB chunks) <= 300 ms, real PC + VPS (ADR-016).
- G7 hard gates: standby RTT p99 <= 40 ms; VPS fsync p99 <= 10 ms; `tailscale ping` direct (no DERP).
- G7 (F16): p50/p95 at n >= 200; **p99 at n >= 1,000** or labelled indicative; hops from per-host monotonic stamps, e2e t0->t7 on the bridge clock.
- G7 (F17): burst of 20 parallel writes + 1 re-allot, UI save p99 <= 500 ms.
- Monthly restore drill (ADR-008, 03-hld-test §5): latest full+WAL + one PITR; pass = ledger match, 0 acked txns missing, within RTO 30 min.
- RSS, latency_ms, AI cost per call to `metric` tables; monthly report (NFR-7).

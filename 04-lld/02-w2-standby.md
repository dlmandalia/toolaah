# LLD W2: compose, standbys, backup (U2.14, U2.15, U2.24) (G4) v0.3, 27-11-26
Nila. Sources: 03-hld-deploy §1-3, 03-hld-test §5-6 (R2f gates), ADR-006/008/014/018, `_reviews/indrajit-g4-lld-w2w3.md` (B1, M1, m1, m2), Lakshmana ruling 27 Nov 07:51 (relays Dipen 07:50): standby is the VPS only. `db.sync_mode` shipped `vps`. B2 backup from the VPS. U2.23 held by Lakshmana. Files: `02-layout-w2w3.md` §2. Off-core tools; none of this counts in core 665 MB.

## 1 U2.14 compose up PC (M33)
`deploy/compose.yaml`: project `toolaah`; services, profiles, limits as 03-hld-deploy §1 (pg 4 GB, core 1 GB, ai 1.5 GB, qwen 6 GB, backup 256 MB, bridge 256 MB); images `@sha256:`; no `environment:`/`env_file:` (CI lint); `command: ["--config","/etc/toolaah/site.toml"]`; Compose `secrets:`; named volumes on WSL ext4; `unless-stopped`; core **`stop_grace_period: 40s`** (A18); NFR-21 healthchecks. `deploy/site/pc/site.toml` (role `prod`, **`db.sync_mode = vps`**). `deploy/pg/`: `postgresql.conf` (`synchronous_commit=on`, `deadlock_timeout=100ms` A14, `wal_sync_method=fdatasync`, **`max_slot_wal_keep_size=20GB`** R2-3), `pg_hba.conf`, `toolaah-pg-init`. **`synchronous_standby_names` is rendered by pg-init from `db.sync_mode`** (required; unset -> core and pg-init refuse to start). No topology constant in compose or conf. New file `contracts/sql/0110_role_mon.sql`: role `toolaah_mon` (`pg_monitor`), `ALTER ROLE toolaah_app, toolaah_mon SET statement_timeout=0` (M2, M3). `ops/restart-check.(sh|ps1)` (HLD deploy §3, ADR-018; A33 approved: sole writer U2.14; U3.10 consumes only, no takes_over). Tailnet = host `tailscaled` Windows service (F18, HLD R2c).
Exit: `docker compose --profile primary --profile local-ai up -d --wait` healthy; `/readyz` 200 only when the VPS is streaming and flush lag <= 50 ms (`sync_mode=vps`; `async`: none required; §6). **G-VPS (pre-build, before U2.14/U2.15 merge):** same-city direct VPS RTT p99 <= 40 ms and fsync p99 <= 10 ms under load. Budget: cold up p50 60 s / p99 180 s / p99.9 300 s (A21, qwen load dominates); healthcheck 5 / 50 / 200 ms (M33).

## 2 Standby rules (U2.15)
- **Linux PG16 only (B1).** Same image digest as the primary; physical replication needs the same platform, glibc and locale. No native-Windows PG, no Windows containers.
- **Topology is data (M1).** The shipped standby is `vps`: `application_name=vps`, slot `slot_vps`, compose profile `standby`, `site.toml` role `standby`. Scripts read `sync_mode` from site.toml; no count in code. **`db.sync_mode` (A26 FINAL, Lakshmana 07:51 / Dipen 07:50):** `async` -> names `''` (RPO > 0). `vps` -> `'FIRST 1 (vps)'` (or `'vps'`). `single_node` (CR-205) -> names `''`, the explicit PC-only opt-in with no standby (0 needed; `synchronous_commit`/`fsync`/`full_page_writes` stay on); chosen only by that config value, `vps` never degrades to it. `any1`/`any2` reserved for later. If the VPS or the link is out, writes return HTTP 503 `QUORUM_LOST` (3001) + an M35 alert; never degrade to async.
- **Checks** (`ops/standby/check.sh`): `pg_stat_replication.sync_state IN ('sync','quorum')` for `vps`; idle lag < 1 MB; `pg_test_fsync` (< 0.2 ms = cache lying, p99 > 10 ms = too slow; m1); host states disk cache mode (no write-back without PLP). M35 alert if `slot_vps` lags > 1 GB or the VPS is absent > 10 min (R2-3). **G7 + G-VPS:** same-city direct VPS RTT p99 <= 40 ms, fsync p99 <= 10 ms, `tailscale ping` direct (no DERP), under load and a 10 MB upload. Commit-wait (RTT+fsync) > 50 ms -> flag Lakshmana. Outage table: §6.
- **A26 FINAL:** shipped `site.toml` sets `db.sync_mode = vps`. Enum stays; unset -> refuse start.

## 3 U2.15 VPS standby (M33) `deploy/site/vps/`, `ops/standby/`
**Gated on G-VPS** and nested virt (PENDING in HLD). Yes: Docker Engine in WSL2 on the VPS (Docker Desktop is unsupported on Server). No: a separate Linux standby host, same files, cost PENDING. Either way `tailscaled` is a Windows service on the VPS host (F18). Budget: empty basebackup <= 5 min; RTT p50 15 / p99 40 / p99.9 90 ms (gate 40, M1 estimate); WAL fsync p50 2 / p99 10 / p99.9 20 ms; promote 10 / 25 / 30 min (M34, NFR-10). `shared_buffers` 1 GB on 8 GB RAM (A22).

## 4 U2.23 held by Lakshmana
No active Files. A30, A31, and the U3.15 H-FSYNC on that host: **HELD** (not deleted).

## 5 U2.24 B2 backup run (M34) `ops/backup-run/**`, `evidence/U2.24/**`
pgBackRest **from the VPS** (ADR-008 R2f; 03-hld-deploy §3). Gated on U2.15 up. Applies `deploy/backup/` (U1.105, read-only): stanza `toolaah`, `backup-standby=y`, `archive-async=y`, repo = Backblaze B2 (S3 API), `repo-cipher-type=aes-256-cbc`, B2 keys and cipher pass only as secret files (no env). Schedule: weekly full, daily incremental, continuous WAL push. Evidence: `pgbackrest check`, `info`, one full + one incremental + a marked event for the PITR drill (U3.21). Budget: full at year-1 size (~11 GB, HLD disk estimate) <= 90 min at 20 Mbps (ASSUME A32); incremental p50 2 / p99 10 / p99.9 20 min; last WAL age p50 30 s / p99 5 min (HLD deploy §1 healthcheck) / p99.9 15 min; pgbackrest <= 256 MB (HLD deploy §1). Retention and cost: ADR-008.

## 6 Outage state × event (shipped `vps`)
States: **streaming** (`vps` streaming and flush lag <= 50 ms) · **flap** (link drop) · **down** (VPS or link out) · **catching-up** (reconnected, lag > 50 ms) · **recovered** (streaming + flush caught up). `recovered` = `streaming` for new work. Core-bin implements; U2.19 and U3.11 cfg 2 cover every row.
Rules: never cancel COMMIT (F3). BEGIN and `/readyz` 200 only in streaming/recovered; else 3001 QUORUM_LOST (HTTP 503), no degrade to async. Catching-up is not "link out" and is not quorum-ok: refuse BEGIN (3001) so COMMIT cannot hold `ledger_head` across catch-up.
|event|from streaming|from flap / down / catching-up|
|---|---|---|
|VPS down|→ down; 3001 QUORUM_LOST (HTTP 503); `/readyz` 503|stay down; same 3001 / `/readyz` 503|
|link flap|→ flap; 3001 QUORUM_LOST (HTTP 503); `/readyz` 503|stay flap or → down; 3001|
|recovery|n/a|→ catching-up until streaming + flush caught up, then → recovered; writes and `/readyz` 200 only then|
|in-flight COMMIT|normal wait; never cancel|3006 HELD; a late detached COMMIT return never marks DONE and never acks the outbox|
|client deadline|3006 HELD; late return never marks DONE, never acks outbox|same 3006 HELD; late return never marks DONE, never acks outbox|

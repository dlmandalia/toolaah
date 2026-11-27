# ADR-008: Deploy-anywhere with Docker Compose
Status: accepted
Date: 2026-11-26 (IST) · Stage: G1 (pre-BRD input; ratify at G3) · Decider: Dipen (22:58: deploy-anywhere via Docker + Compose), recorded by Lakshmana
## Context
The primary is Dipen's own PC (ADR-002), with sync standbys at a second site (ADR-006). The PC may be Windows or Linux; a standby may be another PC or a small cloud VM. We need one install method that is repeatable, pin-able, and does not bake secrets into a machine image. An earlier hosting note rejected WSL2 as a live host. Dipen 22:58 requires Docker Compose, so on Windows the live host is Docker Desktop (WSL2), with the filesystem risks handled in this ADR.

## Decision
- Ship one **Compose file** for every site: primary PC, each standby, a temporary VM, and wa-vm (intake only).
- Services: **postgres** (primary or standby; role in the site file `site.toml`), **core** (Rust API), **wa-bridge** (Node intake: allowlist, dedupe, durable queue, Tailscale call to core), **ai-adapter** (OpenAI primary, local Qwen backup). Compose profiles pick services per site (e.g. `--profile standby` runs only **postgres**).
- Images are pinned by **digest** (`image@sha256:…`), not a moving tag. Promotions are a deliberate version change, tested first.
- **Secrets are not in the image** and not in git. No env vars for config or secrets (Dipen 00:29 IST 27-11). Config lives in a mounted `site.toml` or DB Settings; secrets are per-site files mounted via Compose `secrets:` (DB passwords, Tailscale/OpenAI keys, sheet credentials), mode 600 on the host.
- **Healthchecks** on every service. Compose (or a wrapper) does not declare the stack ready until **postgres** (and **core**, where it runs) is healthy.
- Data on **named volumes**. On Windows/WSL2 the Postgres volume **must sit on the WSL ext4 disk, never on `/mnt/c`** (NTFS fsync is not safe for RPO=0 and is slow). Document the `wsl --import` / Docker Desktop volume path in the runbook.
- **Auto-start on boot** (systemd on Linux; Docker Desktop + Compose restart policies on Windows). Sleep and hibernate off while the desk should be live.
- The same Compose file, different mounted `site.toml`: role primary vs standby, site name, replica slots, Tailscale hostname. No fork of the file per OS.
- This **replaces** “do not use WSL2 as the live host.” WSL2 is required on Windows for Docker Desktop. Risks we must handle: ext4 volume (above), Docker Desktop auto-start, Windows sleep off, no mid-day surprise reboot.

## Consequences
- Install is `docker compose up -d` plus Tailscale/cloudflared, the site `site.toml` and secret files. Moving to a replacement PC is: install Docker, copy `site.toml` + secret files, `up`, restore or promote (ADR-006).
- We must publish and verify image digests, run healthchecks in CI, and add a WSL2 volume check to the Windows runbook and G7 evidence.
- wa-vm runs the same **wa-bridge** image (and existing GOWA). **core** / **postgres** stay on the PC + standbys.
- Rejected: uns tagged `latest` images; secrets baked into images; Postgres data on `/mnt/c`; a second, OS-specific install path.

## Evidence / links
- `/workspace/bullion/no-excel-structure.md` §2.1 (Deploy-anywhere)
- `/workspace/bullion/walkthrough-booking.md` (wa-bridge, core, postgres, ai-adapter)
- ADR-002 (primary host), ADR-006 (RPO=0 standbys)

**Amendment (27-Nov 07:07/07:10 IST, Dipen via Lakshmana; R2e):** The sync standby site is Dipen's **Windows Server 2022 VPS**, not an Oracle VM and not a second on-site machine. This supersedes "a standby may be another PC or a small cloud VM" above and the two-standby wording in ADR-006 (same-day amendment). Specs known: 8 cores, 8 GB RAM, 100 GB disk, full admin RDP. Provider has **no** backups. Still **PENDING** (must not block the build): nested virt, SSD type, provider, tailnet RTT to the primary.

- **Tailscale on the VPS:** `tailscaled` as a Windows service, start at boot.
- **Path 1** (nested virt yes): Docker Engine **inside WSL2** (Docker Desktop is not supported on Windows Server). Compose `--profile standby`, PG16 in the same image as the primary, volume on WSL ext4.
- **Fallback** (no nested virt): native Windows PG16 — **dropped in R2f** (Linux primary → Windows physical standby unsupported). Separate Linux host instead (cost PENDING).
- Topology is **one** sync standby (`synchronous_standby_names = 'standby_vps'`, `synchronous_commit=on`). VPS or link down blocks writes (503 / 3001 `QUORUM_LOST`).
- **Offsite 3rd copy** (not the RPO=0 path; RPO=0 stays the sync standby). Tool: **pgBackRest** (MIT; C native binary, no managed runtime; LICENSE https://github.com/pgbackrest/pgbackrest/blob/main/LICENSE, fetched 27-Nov-2026; Vibhishana to confirm). Runs on the standby. WAL archive + nightly backup (weekly full, daily incremental) taken **from the standby**, `repo-cipher` AES-256, pushed to **Backblaze B2** (S3 API). Price (https://www.backblaze.com/cloud-storage/pricing, fetched 27-Nov-2026 IST): **$6.95/TB-month** ($0.00695/GB-month), first 10 GB free, uploads free, egress free up to 3x storage then $0.01/GB. Year-5 offsite ~160 GB (4 weekly compressed fulls + incrementals + 14 d WAL) ≈ **$1.04/mo** after the free 10 GB — under $5.
- **100 GB VPS retention (desk load A):** live data = events 2 KB × 5,000/day ≈ 4 GB/yr + docs 200 KB × 100/day ≈ 7 GB/yr → **11 GB/yr, 55 GB at 5 years**. WAL ≈ 0.15 GB/day. Local: live replica + ≤ 4 GB WAL/staging; **no retained local base backups** after offsite verify (one staging slot, overwritten). Budget: OS+pagefile+Tailscale+tools ≤ 25 GB, data 55 GB, staging 4 GB, reserved **16 GB (16% headroom)** at year 5. Alert if free < 20 GB. If OS or a WSL vhdx exceeds 25 GB, add disk before year 5. Offsite retain: 4 weekly fulls, daily incrementals, WAL for PITR ≥ 14 days.
- **Restore drill (monthly, with the failover drill):** restore latest full+WAL, and one PITR to a marked event, onto a throwaway instance or `compose.test.yml` `--profile db` (03-hld-test.md). Pass: `ledger_head` hash and live row counts match the standby as of backup end; 0 acked txns missing vs standby `flush_lsn`; completes within RTO 30 min (NFR-10).
- **Open (Indrajit):** recheck standby `flush_lsn` latency vs NFR-2 UI save p95 ≤ 300 ms once tailnet RTT is known.

**Amendment (27-Nov 07:33 IST, Indrajit G4 B1/M1 + Dipen via Lakshmana; R2f):** Standbys are **Linux only**. A native Windows PG16 standby is dropped: the primary is Linux, and Linux → Windows physical standby is unsupported (collation / binary compat).

- A second local Linux sync standby was added here. **Withdrawn 07:51** (next amendment).
- **VPS** (Win Server 2022): sync standby and the backup source. Path = Docker Engine in WSL2 if nested virt; else a **separate Linux host** (cost → Dipen, PENDING). Nested virt must not block the build. PENDING also: VPS city, SSD type, provider.
- **pgBackRest source = VPS** (B2 uses VPS bandwidth; no provider backups; I/O off the primary). R2e tool/price/retention/drill still apply ("from the standby" = from the VPS).
- **Pre-build / G7 (NFR-18):** same-city direct VPS RTT p99 <= 40 ms, VPS fsync p99 <= 10 ms under load, Tailscale path direct (no DERP). Mapped in 03-hld-nfr.md and 03-hld-test.md.

**Amendment (27-Nov 07:51 IST, Dipen via Lakshmana; R2g):** VPS-only sync standby, superseding the 07:33 two-standby text. `db.sync_mode = vps` (shipped; renders `FIRST 1 (vps)`); reserved `any1`/`any2`. If the VPS or its link is down, writes **503 / 3001 `QUORUM_LOST`**; in-flight COMMIT => **503 / 3006 HELD**; never degrade to async. `toolaah_mon` dedicated ack conn (M3) and `max_slot_wal_keep_size = 20 GB` stay. Lag alert: idle lag >= 1 MB or `sync_state` not in (`sync`,`quorum`).

**Amendment (27-Nov 08:12 IST, Lakshmana; R2h):** 100 GB VPS + 20 GB WAL cap accepted (year 5 = 100 GB, 0% headroom). Year 3 = 78 GB (22% free); year 4 = 89 GB (11%). Alert if free < 25 GB. Year-3 disk resize review (no cost change now).

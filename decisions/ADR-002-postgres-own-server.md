# ADR-002: PostgreSQL on Dipen's own PC (core-vm superseded)
Status: accepted
Amendment (Lakshmana 27-Nov IST): v1 has no login and no public exposure. Access is tailnet (Tailscale) only; cloudflared is off. The cloudflared + password-login line in Decision is superseded for v1.
Date: 2026-11-26 (IST) · Stage: G1 (pre-BRD input; ratify at G3) · Decider: Dipen (22:39 own server, not Supabase; 22:46 no new Oracle VM, host = his PC), recorded by Lakshmana
## Context
The Google Sheet cannot be locked. Dipen 22:39: the database goes on **our own server**, not Supabase. A v0.5 draft picked a new paid Oracle VM (`core-vm`). Dipen 22:46: **no new Oracle core-vm**; Postgres and the core run on **his own server/PC**. `wa-vm` has about 1 GB RAM and holds the WhatsApp session, so it must not host the database.

## Decision
- **PostgreSQL 16**, plain SQL, no vendor features, on **Dipen's PC** (Windows or Linux — confirmed before P1). The Rust core, sheet mirror, backup agent and UI origin run on the same machine. Postgres listens on **localhost only**.
- `wa-vm` stays the WhatsApp front door. It reaches the core through an **outbound-only Tailscale** (WireGuard) tunnel. **No static IP, no port-forward, no public Postgres.** The team/client UI is published with **cloudflared** (password login; clients need no VPN).
- The app role has no `UPDATE`/`DELETE` on ledger tables; people and bots have no DB login.
- If the PC is off, asleep or updating: wa-vm **queues durably** and sends a **holding reply in under 60 s**. The business write waits until the PC is back. The 60 s *completed-write* target holds only while the PC (and the RPO=0 quorum, ADR-006) is up.
- Not `wa-vm`. Not a new Oracle VM as the live host. Not Supabase. On Windows, the live host is **Docker Desktop (WSL2)** — see ADR-008 (Postgres volume on WSL ext4, not `/mnt/c`; auto-start; sleep off).
- **RPO=0** and the second-site sync standbys are **ADR-006** (this ADR is the primary host only).

## Consequences
- The primary is a single machine: sleep, power and Windows Update are operational risks. Sleep/hibernate must be off in trading hours; core, Postgres and Tailscale start on boot; a UPS is strongly recommended.
- Recovery of a dead primary is: fence it, promote a sync standby (ADR-006), or restore from WAL archive onto a replacement PC.
- We own patching, monitoring, disk-full alerts. Alerts go to Lakshmana.
- Facts still needed from Dipen: OS, CPU/RAM/disk, 24×7 hours, UPS, internet, Tailscale/cloudflared OK, and whether this is the 32 GB LLM PC (see structure §2.1).

- Deploy-anywhere Compose, image digests, WSL2 volume rules: **ADR-008**.

## Evidence / links
- `/workspace/bullion/no-excel-structure.md` §2.1
- ADR-006 (RPO=0 replicas)
- `/workspace/kitchen/decisions/ADR-002-database-stack.md`, ADR-002b (Windows PostgreSQL)

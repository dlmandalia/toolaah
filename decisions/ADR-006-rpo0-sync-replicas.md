# ADR-006: RPO=0 with synchronous standbys
Status: accepted (RPO=0); RTO value still pending
Date: 2026-11-26 (IST) · Stage: G1 (pre-BRD input; ratify at G3; **model-check at G4**, rerun at G7) · Decider: Dipen (N4 22:50: data-loss limit = zero), recorded by Lakshmana
## Context
Dipen set the data-loss limit to **zero** (RPO=0). The primary database is on his PC (ADR-002). A PC can sleep, lose power, or fail. A WAL archive alone is asynchronous and can lose the last un-archived writes. A single sync replica that is down would also stop all writes.

## Decision
- Primary Postgres on Dipen's PC. **Two streaming standbys at a second physical location** (or two locations), with `synchronous_commit = remote_apply` (or `on`) and `synchronous_standby_names` set so a commit waits for one of two standbys.
- A write is committed only after at least one standby has applied it. **Never degrade to async** to keep the desk up — that would break RPO=0.
- If fewer than one standby is reachable: **block writes**. wa-vm sends a holding reply and queues the message. The UI shows the desk cannot save.
- Plus an **off-site WAL archive** (and nightly dump) for PITR if both sites are lost. This copy is asynchronous and does not replace the standbys.
- **Failover is manual, with fencing:** confirm the old primary is powered off or fenced so it cannot accept writes, promote one standby, point the core and Tailscale at it, verify. Automatic failover is out of v1 (split-brain).
- **Proposed RTO: 15–30 minutes** when a named person is available to run the runbook; longer if no one is there. Dipen still sets the formal RTO.
- Sync commit adds one RTT (tens of ms in India). That stays inside the 300 ms UI save and the 60 s WhatsApp SLA.
- **G4 must ship a kitchen-model-check** (`stateright = "=0.31.0"`, vendor + lockfile) of write, replica down, quorum, fence-and-promote, and "no degrade to async". Indrajit reviews at G4; Agastya reruns at G7. Monthly failover drill is a G7/live check.

## Consequences
- We need a second physical site and two standby machines (spec in structure §2.1). Preferred: machines Dipen controls at another office or home. Alternative: one or both standbys as a small **cloud VM in India used only as a replica**, not as the live host (he rejected a new Oracle VM for the primary).
- Writes stop if *both* standbys (or their links) are down, or if the primary is down (until a human promotes). The WhatsApp acknowledgement still goes out in under 60 s.
- More operations work: monitoring of lag and quorum, fencing runbook, UPS and always-on power at each site.
- Rejected: async-only backup as the RPO=0 mechanism; automatic failover in v1; silent degrade to async; a second disk in the same PC as the only replica.

## Evidence / links
- `/workspace/bullion/no-excel-structure.md` §2.1 (RPO=0)
- `/home/box/agent-data/workflows/kitchen-model-check/SKILL.md`
- `/workspace/kitchen/tools/examples/stateright-min/`
- ADR-002 (primary host)

**Amendment (27-Nov, Indrajit #11, Lakshmana):** Amended by ADR-018: `synchronous_commit = on` (remote flush) only; `remote_apply` is dropped.

**Amendment (27-Nov 07:10 IST, Dipen via Lakshmana; NFR-22, R2e):** v1 has **one** sync standby, on Dipen's Windows Server 2022 VPS (Tailscale), not two machines and not an Oracle VM. `synchronous_standby_names = 'standby_vps'`. A VPS or link outage blocks writes (no silent degrade to async). Host path, fallback, offsite 3rd copy and 100 GB retention: ADR-008 amendment of the same date. The two-standby / one-of-two-names and "cloud VM in India" lines above are historical.

**Amendment (27-Nov 07:33 IST, Indrajit G4 B1/M1 + Dipen via Lakshmana; R2f):** Briefly added a second local Linux sync standby (WSL2). **Withdrawn 07:51** (see next amendment). Native Windows PG fallback stays dropped (Linux primary → Windows physical standby unsupported). If no VPS nested virt: separate Linux host (cost PENDING).

**Amendment (27-Nov 07:51 IST, Dipen via Lakshmana; R2g):** VPS-only sync standby. `db.sync_mode = vps` (shipped; renders `FIRST 1 (vps)`); reserved `any1`/`any2`. If the VPS or its link is down, writes **503 / 3001 `QUORUM_LOST`**; in-flight COMMIT => **503 / 3006 HELD**; never degrade to async (RPO=0). Pre-build gate (NFR-18): same-city direct VPS RTT p99 <= 40 ms, fsync p99 <= 10 ms under load, no DERP. Detail: ADR-008.

**Amendment (27-Nov, M2 / R2g):** User-visible ack is at COMMIT return (`synchronous_commit=on` proves flush). The `flush_lsn` gate is only for UNKNOWN and startup/pre-restart rows. Detail: ADR-018, LLD `02-w2-core-bin.md` §1.

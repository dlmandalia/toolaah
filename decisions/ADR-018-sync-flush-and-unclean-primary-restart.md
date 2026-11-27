# ADR-018: Sync flush (`on`), and no writes after an unclean primary restart until LSN is safe
Status: proposed (G3; reviewers Indrajit + Dipen; model-check at G4)
Date: 2026-11-27 (IST) · Stage: G3 · Product: toolaah · Decider: Vishwakarma, from Indrajit G3 #10, #11

## Context
ADR-006 (amended 27-Nov 07:51/08:12): one Linux VPS sync standby, `db.sync_mode = vps` (shipped; renders `FIRST 1 (vps)`; reserved `any1`/`any2`), `synchronous_commit = on`. VPS or link down => 503 / 3001 `QUORUM_LOST`; in-flight COMMIT => 503 / 3006 HELD; never degrade to async. (Earlier drafts used a two-name sync list or `remote_apply`.) NFR-8 needs an acked event durable in 2 places; v1 has no standby reads. The primary may be Windows + Docker Desktop WSL2: fsync passes ext4 -> vhdx -> Hyper-V -> host NVMe, and a consumer NVMe write cache may not flush honestly. If the primary loses acked WAL in a power cut, it restarts behind the standby, and new writes would diverge from the replica that holds the acked data.

## Decision
- `synchronous_commit = on` (remote flush), not `remote_apply`. Replay time and apply-conflict tails leave the commit path. Revisit only if a standby read-your-write need appears. **Ack (M2, 27-Nov):** a UI 200 or outbox delivery is released at COMMIT return. Only UNKNOWN and pre-restart rows wait on `flush_lsn` (`AckGate`). New commits do not use the gate.
- **Unclean restart rule:** after a crash or power loss the primary starts read-only (`default_transaction_read_only = on`; core `/readyz` = fenced). `ops/restart-check` compares the primary's WAL end LSN with each reachable standby's flush LSN. Writes resume only if primary LSN >= max standby flush LSN. Else: promote that standby (ADR-006 runbook) and `pg_rewind` the old primary into a standby.
- **Flush honesty evidence before go-live:** a power-pull test on the real PC (n >= 10 pulls under load, 0 acked txns missing on the standby), or an NVMe model on a qualified list (power-loss protection or honest FUA).
- The G4 model-check adds "unclean restart behind the standby": the correct model never accepts a write that diverges; a broken variant (resume without the LSN check) must fail. **G3-delta F15:** a note number is never acked or posted before VPS flush (ack at COMMIT return, M2); add this case to the same model-check list.

## Consequences
- Slightly lower commit latency and a smaller tail than `remote_apply`.
- After any unclean shutdown, a human or the script must clear the fence; this adds minutes to recovery but never loses acked data (NFR-8, RPO=0).
- A power-pull test is needed on Dipen's PC before go-live (G7 evidence).
- Rejected: `remote_apply` (cost without a reader); trusting consumer fsync without a test; automatic resume after an unclean restart.

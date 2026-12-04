# ops/model-check (U2.19, M34)

Stateright models for the designs where a wrong ordering loses or doubles data
(`.claude/skills/kitchen-model-check`, gate G4). Own Cargo workspace, excluded
from the root workspace (A16); `stateright = "=0.31.0"` pinned, `Cargo.lock`
committed. Nothing here links to `crates/**` or `contracts/**`: error codes 3001
and 3006 are plain constants.

## Models

| model | file | LLD `04-lld/02-w2-ops.md` §4 item | requirement |
|---|---|---|---|
| replication | `src/replication.rs` | write + COMMIT-return ack, UNKNOWN/startup gate, VPS down, link flap, recovery, in-flight COMMIT -> 3006 HELD, BEGIN gate / 3001 QUORUM_LOST, quorum, fence+promote, never degrade to async, unclean primary restart vs standby LSN | NFR-8 |
| race | `src/race.rs` | claim lease (task_deadline t0+57.85 s, lease t0+62.85 s), CAS take-over + attempt_id fence, sweeper every 10 s, panic, expiry, A27 release then take-over | NFR-16 |
| dupkey | `src/dupkey.rs` | NFR-25 dup_key race | NFR-25 |

### Replication (NFR-8)

Built from `SyncMode` (M1, topology is data); no standby count or quorum size
appears anywhere else.

| `SyncMode` | `synchronous_standby_names` | standbys | required flushes per ack |
|---|---|---|---|
| `Async` | `''` | 1 | 0 |
| `Vps` (shipped) | `FIRST 1 (vps)` | 1 | 1 |
| `Any1` (reserved) | not rendered yet | 2 | 1 |
| `Any2` (reserved) | not rendered yet | 2 | 2 |

Where each scenario lives (`Action` in `src/replication.rs`):

- Write and ack at COMMIT return only after the required standbys flushed the
  txn (`flush_lsn >= commit LSN`): `Begin`, `Ship`, `Ack`.
- UNKNOWN / startup gate: `Outage::Unknown`, left only by `ConfirmStreaming`.
- Standby down, link flap, reconnect, catch-up: `StandbyDown`, `LinkFlap`,
  `Reconnect`, `CaughtUp`; `ReplicationModel::recompute` applies the
  `02-w2-standby.md` §6 transitions (streaming, flap, down, catching-up, recovered).
- BEGIN only in streaming / recovered, else 3001 QUORUM_LOST: `Begin` ->
  `TxnPhase::Refused`. `/readyz`: `ProbeReadyz` (200 only in the same states).
- 3006 HELD: `InFlightHeld` (in-flight COMMIT outside streaming) and
  `ClientDeadline`. `LateCommitReturn` is the detached COMMIT returning later:
  it never sets DONE or the outbox ack.
- Quorum counting: `flushed_on(...) >= required` for `Any1` / `Any2`.
- Fence + promote after primary-site loss: `LosePrimarySite`, `FencePromote`
  (the reachable standby with the highest `flush_lsn`).
- Unclean primary restart: `PrimaryCrash { lose_tail }` (the disk may lose the WAL
  tail) then `RestartCheck`: resume only if WAL end LSN >= max reachable standby
  `flush_lsn`, else promote that standby. The check and promote wait until
  `n - k + 1` standbys are reachable (see `evidence/U2.19/defects.md`).

Properties:

| | property | kind | modes |
|---|---|---|---|
| (a) | `rpo_zero`: no acked txn missing from the promoted node (or the resumed primary) | always | all but `Async` |
| (b) | `never_degrade`: effective mode never async; every ack has the required flushes | always | all but `Async` |
| (c) | `late_commit`: a COMMIT return after 3006 HELD never gives DONE or an outbox ack | always | all |
| (d) | `gates`: BEGIN and `/readyz` 200 only in streaming or recovered | always | all |
| (e) | `acked_txn_lost`: promoted node misses an acked txn (RPO > 0) | sometimes | required for `Async`; must stay unreachable for the others |

`witness: ...` properties are non-vacuity checks (3001 refused, 3006 held, late
return, write after recovery, promote after an ack, unclean restart resumes /
promotes). A correct run fails if one is not reachable.

### Race (NFR-16)

One message key, two workers. Ticks of 5 s: task deadline rounded up
(57.85 s -> 12), lease rounded down (62.85 s -> 12), sweeper every 2 ticks, so
take-over gets its earliest legal moment. `CommitStart` opens the write txn before
the deadline; `CommitEnd` is the detached COMMIT (never cancelled, F3) with the
fenced `UPDATE ... WHERE attempt_id = $mine AND state = 'IN_PROGRESS'`.
`Release` is A27 `release_own` (`lease_until = now()`, owner-checked,
`IN_PROGRESS` only). `Panic`, lease expiry, the sweeper (`Tick` re-queues an
expired claim, or FAILs it after 3 attempts) and `TakeOver` (CAS on
`lease_until <= now`) cover the rest.

Properties: `single_winner` (always, at most one attempt commits per key) and
`superseded_never_commits` (always, only the current `attempt_id` commits).
Witnesses: take-over commits, A27 release then take-over commits, panic + expiry
take-over, a superseded attempt is fenced and rolls back, sweeper FAIL.

### Dup-key (NFR-25)

Two messages, same dup_key (party+qty+prem+day), different msg_ids, interleaved
pre-check `SELECT` and `INSERT`. The unique dup_key guard turns a conflicting
insert into a hold. Properties: `at_most_one_trade` (always),
`held_writes_nothing` (always); witness: one trade written, the other held and
asked (sometimes).

## Broken variants

One flag per model on the same model type (`.broken()` in code, `--broken` on
the runner). A broken run stops at its first counterexample to the targeted
property and exits 1.

| model | bug | must break |
|---|---|---|
| replication | degrade to async when the quorum is lost (ADR-006) | `rpo_zero` or `never_degrade` (run with `--sync-mode vps`) |
| race | commit without the `attempt_id` fence | `single_winner` |
| dupkey | no unique dup_key guard | `at_most_one_trade` |

## State bounds and budget

| model | bounds | unique states (BFS) |
|---|---|---|
| replication `vps` | 3 txns, 1 standby, 1 primary crash | 665,300 |
| replication `any1` | 3 txns, 2 standbys, 1 primary crash | 12,529,256 |
| replication `any2` | 3 txns, 2 standbys, 1 primary crash | 6,096,568 |
| replication `async` | 3 txns, 1 standby, 1 primary crash | 199,460 |
| race | 2 workers, 28 ticks (140 s), 3 attempts | 69,158 |
| dupkey | 2 messages | 14 |

Budget (M34 A): full correct run <= 30 min and <= 4 GB. Measured on the PC
(WSL2, 16 logical CPUs): about 1 min wall and 1.8 GB peak RSS
(`evidence/U2.19/linux.log`). `Any1` dominates; raise `max_txns` only after
re-measuring.

## Commands

Linux (WSL2):

```
cd /mnt/c/toolaah-wt/U2.19
cargo nextest run --manifest-path ops/model-check/Cargo.toml
cargo run --release --manifest-path ops/model-check/Cargo.toml -- all
cargo run --release --manifest-path ops/model-check/Cargo.toml -- replication --sync-mode vps
cargo run --release --manifest-path ops/model-check/Cargo.toml -- replication --sync-mode async
cargo run --release --manifest-path ops/model-check/Cargo.toml -- replication --sync-mode vps --broken
cargo run --release --manifest-path ops/model-check/Cargo.toml -- race --broken
cargo run --release --manifest-path ops/model-check/Cargo.toml -- dupkey --broken
```

Windows (pwsh):

```
Set-Location C:\toolaah-wt\U2.19
cargo nextest run --manifest-path ops/model-check/Cargo.toml
cargo run --release --manifest-path ops/model-check/Cargo.toml -- all
cargo run --release --manifest-path ops/model-check/Cargo.toml -- replication --sync-mode vps --broken
cargo run --release --manifest-path ops/model-check/Cargo.toml -- race --broken
cargo run --release --manifest-path ops/model-check/Cargo.toml -- dupkey --broken
```

The PC has no Windows-native cargo; the Windows evidence runs cargo in WSL2
launched from Windows PowerShell (`powershell.exe -> wsl.exe`), as in
`evidence/CR-036`.

Runner: `toolaah-model-check [all|replication|race|dupkey] [--sync-mode async|vps|any1|any2] [--broken]`.
No argument = `all` (every correct configuration). Exit 0 = all properties hold;
1 = a property failed (counterexample printed); 2 = bad usage.

## A FAIL on a correct variant

A counterexample on a correct (non-broken) variant is a design defect. Report it
with the printed path in the unit's `defects.md` and send it to the design owner.
Do not patch the model or weaken the property to make it pass.

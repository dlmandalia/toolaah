# U2.19 defects and merger handoffs

## Handoff 1: CI trigger for the model check (merger)

`04-lld/02-w2-ops.md` §4 asks for the model check to run in CI nightly and on
every change under `ops/model-check/**`. `.github/workflows/**` is not in this
unit's owned paths (`ops/model-check/**`, `evidence/U2.19/**`), so no workflow
was added. The merger (or the CI owner) needs to add a job that runs, from the
repo root:

```
cargo nextest run --manifest-path ops/model-check/Cargo.toml
cargo run --release --manifest-path ops/model-check/Cargo.toml --locked -- all
```

triggered by `schedule` (nightly) and by `push` / `pull_request` with
`paths: ["ops/model-check/**"]`. Budget: about 1 min and 1.8 GB on the PC
(`linux.log`); the LLD cap is 30 min and 4 GB.

## Handoff 2: `factory/checks.sh` does not build `ops/model-check`

`factory/checks.sh` runs the root workspace only, and `ops/model-check` is
excluded from it (A16). `factory/**` is protected, so this unit did not add it.
Until Handoff 1 lands, the model check runs only by hand (commands above).

## Design flaws found by the correct models

None. Every correct configuration passes: replication under `vps`, `any1`,
`any2` (RPO=0, never degrade, late COMMIT, gates) and `async` (late COMMIT,
gates, with RPO > 0 shown reachable), the race model and the dup-key model
(`linux.log`, `windows.log`).

## Design clarification: how many standbys the restart check must reach

`03-hld-deploy.md` §3 says an unclean primary resumes writes only if its WAL end
LSN >= the max *reachable* standby `flush_lsn`, else that standby is promoted.
It does not say what happens when too few standbys are reachable. The model
makes `RestartCheck` and `FencePromote` wait until `n - k + 1` standbys are
reachable (enough to intersect every ack quorum; derived from `SyncMode`). For
the shipped `vps` (1, 1) that means: the VPS must be reachable before the
restart check decides. With this rule all properties hold.

The rule is load-bearing. As a sensitivity check (a temporary local edit to
`reachable_needed`, not committed), letting the check decide with 0 reachable
standbys under `vps` breaks RPO=0:

```
always rpo_zero: VIOLATED, counterexample:
   1. Begin(0)                 (refused: startup gate)
   2. CaughtUp(0)
   3. ConfirmStreaming
   4. Begin(1)
   5. Ship(0)
   6. StandbyDown(0)
   7. Reconnect(0)
   8. CaughtUp(0)
   9. Begin(0)
  10. Ship(0)
  11. Ack(0)                   (txn 0 acked, flushed on the VPS)
  12. ProbeReadyz
  13. StandbyDown(0)
  14. PrimaryCrash { lose_tail: true }   (primary loses txn 0 from its WAL)
  15. RestartCheck             (VPS unreachable: primary resumes without txn 0)
  final state: primary Up, wal [1]; VPS wal [1, 0]; txn 0 done + outbox acked
```

Under `any1` (2, 1), deciding with 1 reachable standby (instead of 2) breaks
RPO=0 the same way. Ask for U2.14 (`ops/restart-check.(sh|ps1)`): when the VPS
is unreachable, stay fenced and wait (or escalate); never resume on "no
reachable standby". This is a clarification for the design owner, not a
failure of the shipped design as modelled.

## Modelling notes (not defects)

- Timing is discrete (5 s ticks). The task deadline is rounded up (57.85 s -> 12
  ticks) and the lease rounded down (62.85 s -> 12 ticks), so take-over gets its
  earliest legal moment and can overlap a detached COMMIT that started before the
  deadline. The attempt_id fence is what keeps a single winner in that overlap.
- The 50 ms flush-lag bound is a link state (`Streaming` vs `CatchingUp`), not a
  clock value.
- Promote picks the reachable standby with the highest `flush_lsn`; this matters
  only for the reserved `any1` / `any2` modes.

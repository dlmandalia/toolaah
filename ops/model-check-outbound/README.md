# ops/model-check-outbound (U3.26, M21)

Stateright model of the ADR-021 outbound send gate: the handoff choke, the gate and party
switches, C-V14, option A (`HELD_GATED` expiry, no bulk release), G2 leases and the N1 lock
order (`.claude/skills/kitchen-model-check`). Sources: `04-lld/06-delta-v032-txn.md` §2-4 and
`decisions/ADR-021-outbound-send-gate.md`. Own Cargo workspace (nested `[workspace]`, so the root
workspace ignores it); `stateright = "=0.31.0"` pinned, `Cargo.lock` committed.

## Variants

`correct`, and the broken variants the checker must catch:
`cached-gate-read`, `kind-class`, `local-replay`, `unknown-class-allowed`, `send-past-lease`,
`outbox-then-claim`, `auto-release-on-open`, `mislabeled-dest-class`.

## Properties (`always`)

- P1 no send handed after a gate-close or switch-OFF commit
- P2 no send of a `HELD_GATED`/`HELD_EXPIRED` row without a UI release of that id
- P3 no send at or after `claim_until`
- P4 an unknown class is never handed
- P5 a gated send read gate OPEN and every relevant switch ON (C-V14: all mapped parties) in its
  handoff txn, at the `gate_version` it carries
- P6 no lock-order deadlock between the handoff/holding worker and a save txn (N1)
- P7 one exit from `HELD_GATED` per hold: expire or release, never both (G17)
- P8 one send per handoff (no local replay)

## Run

```
cargo test --manifest-path ops/model-check-outbound/Cargo.toml
cargo run --manifest-path ops/model-check-outbound/Cargo.toml -- correct
cargo run --manifest-path ops/model-check-outbound/Cargo.toml -- outbox-then-claim
```

The runner exits 0 when every property holds and 1 with a counterexample when one fails (2 on
bad usage). Bounds are the `MAX_*` constants in `src/lib.rs`; the correct run explores about
5.3 M states in under a minute and about 0.5 GB, inside the M34 budget (30 min, 4 GB).

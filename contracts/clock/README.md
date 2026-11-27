# toolaah-clock

M00 injectable time source. The `Clock` port (`now_utc`, `today_ist`, `monotonic`,
`sleep_until`) with two implementations:

- `SystemClock`: the only code that reads system time. Built only in binaries' `main`.
- `FakeClock`: for tests. `set` moves wall time only; `advance` moves wall and monotonic
  time together and wakes due sleepers. Clones share state.

`sleep_until` returns a plain boxed `std` future that works on any executor (it only uses
`std::task::Waker`), so no async runtime dependency is needed. Time types `UtcTime`
(microseconds since the epoch), `IstDate` (UTC+05:30, no DST) and `Mono` live here.

Design sources: `03-hld-test.md` §4, ADR-019, `04-lld/01-budgets-common.md` §1 and §4.

## Test

```
cargo test --manifest-path contracts/clock/Cargo.toml
cargo clippy --manifest-path contracts/clock/Cargo.toml --all-targets -- -D warnings
```

## Constraints

Std only: no dependencies of any kind, no `workspace = true` keys, and no dependency on
`toolaah-types`. There is no root Cargo workspace yet, so the crate builds on its own with
`--manifest-path`. Re-exporting `Clock` from `toolaah-ports` is U0.7.

## U0.9 handover

Add `contracts/clock` (and `contracts/types`) as workspace members. The issue's
`cargo nextest run --workspace -E 'test(/types_clock/)'` then selects these tests.

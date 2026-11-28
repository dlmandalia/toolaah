# U1.79 defects and gaps

Updated 2026-11-28 against `origin/main` = `7b4b74c`. No `Cargo.toml`,
`Cargo.lock`, `contracts/**` or sibling module was edited.

## 1. Dependency gap (resolved by CR-002, one test-only gap left)

Round 1 (2026-11-27, `origin/main` = `03e04de`) was blocked: the root
`Cargo.toml` excluded `contracts` and `toolaah-ai-adapter/Cargo.toml` had no
contract crates. CR-002 (PR #246) fixed this on `main`: `contracts/{ports,
types,clock}` are workspace members and the crate now depends on
`toolaah-ports` and `toolaah-types`.

`src/mock/` uses `AttemptOutcome`, `ExtractRequest`, `Clock` and `Mono` from
`toolaah_ports`, which re-exports `toolaah_clock::{Clock, Mono, UtcTime}`
(`contracts/ports/src/lib.rs:17`). No local copy of any contract type ships.

One gap left, test-only: the crate has no `toolaah-clock` dev-dependency, and
`toolaah_ports` does not re-export `toolaah_clock::FakeClock`. The tests
therefore use a test stand-in, `toolaah-ai-adapter/tests/mock/support.rs`
`FakeClock`, which implements the real `toolaah_ports::Clock` trait with the
same semantics (monotonic time starts at zero and moves only on `advance`,
which wakes due sleepers). `crates/toolaah-idem/tests/idem/support.rs` does
the same. To use the real one, M00/merger would add (CR per
`04-lld/02-shared-files.md` rows 7-8):

`toolaah-ai-adapter/Cargo.toml`, `[dev-dependencies]`:

```toml
toolaah-clock = { workspace = true }
```

## 2. `Role` has no `test` variant

`contracts/ports/src/dto.rs` `Role` has only `Primary`, `Standby` and `Wa`.
`03-hld-test.md` §3 says the mock provider is allowed only under role `test`.
U1.79's role gate therefore takes a plain `is_test_role: bool` and does not
depend on `Role`. The start-up wiring unit (W2, `04-lld/02-w2-core-bin.md`
step 7) must map its role to `is_test_role`, or a CR via M00 must add the
variant.

## 3. Chain trait not yet available

`toolaah-ai-adapter/src/chain/mod.rs` on `main` is still the U0.9 stub
(`//! Stub created by U0.9; owned by U1.74.`). U1.74 has not merged a
provider trait, so U1.79 defines its local seam (`StepProvider`) in
`src/mock/` (spec Requirement 3) and does not implement a chain trait. When
U1.74 lands, a thin wrapper in `src/mock/` can adapt `MockProvider` to it.

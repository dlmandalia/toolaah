# U1.77 defects

## D1: toolaah-ai-adapter cannot reach the ports or the clock (blocker, 2026-11-27)

U1.77 (#90) builds the `claude:haiku` provider step. Its result carries
`toolaah_ports::AttemptOutcome` (`contracts/ports/src/dto.rs`), its deadline is
a `toolaah_clock::Mono`, it reads time through `Arc<dyn toolaah_clock::Clock>`,
and its tests drive `toolaah_clock::FakeClock`. The crate cannot name any of
these on `origin/main` at `03e04de`:

- `toolaah-ai-adapter/Cargo.toml` has no `toolaah-ports` or `toolaah-clock`
  dependency (only axum, hyper, serde, serde_json, sha2, tokio; dev:
  async-trait, mockall).
- The root `Cargo.toml` still has `exclude = ["ops/model-check", "contracts"]`,
  so `contracts/{ports,types,clock}` are not workspace members.

Both manifests are outside U1.77's owned paths (spec requirements 1 and 15),
so the build stopped before any provider code or test was written.

### Needed from the merger (U0.0 / ADR-011 pre-stage)

In `toolaah-ai-adapter/Cargo.toml`:

```toml
[dependencies]
toolaah-ports = { path = "../contracts/ports" }
toolaah-clock = { path = "../contracts/clock" }
```

or the equivalent workspace entries once `contracts` moves into `members`,
plus the matching `Cargo.lock` update. `FakeClock` is not feature-gated in
`toolaah-clock`, so no extra dev-dependency is needed. Re-queue U1.77 after
that lands; the spec needs no other change.

### Resolved (2026-11-28)

CR-002 (PR #246) made `contracts/{ports,types,clock}` workspace members and
gave `toolaah-ai-adapter` a `toolaah-ports` dependency. `toolaah_ports`
re-exports `Clock`, `Mono` and `AttemptOutcome`, so the provider builds with
no manifest change. Round 2 merged `origin/main` and built U1.77 on it.

## D2: `toolaah_clock::FakeClock` is not reachable from this crate (minor, open)

`toolaah-ai-adapter` depends on `toolaah-ports` but not directly on
`toolaah-clock`, and `toolaah_ports` re-exports `Clock`, `IstDate`, `Mono` and
`UtcTime` only, not `FakeClock` or `Sleep`. `tests/claude/support.rs` therefore
carries a small test-only `FakeClock` with the same semantics (monotonic time
starts at zero and moves only on `advance`, which wakes due sleepers). No
manifest was edited. If a later unit adds
`toolaah-clock = { workspace = true }` to the crate's `[dev-dependencies]`, the
test fake can be swapped for `toolaah_clock::FakeClock`.

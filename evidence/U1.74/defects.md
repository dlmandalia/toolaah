# U1.74 defects

## D1: `toolaah-ai-adapter` cannot use `toolaah_ports` or `toolaah_clock`

Status: resolved on `main` by CR-002 (PR #246): `contracts/{ports,types,clock}`
are workspace members and `toolaah-ai-adapter/Cargo.toml` depends on
`toolaah-ports` (round 2, merged at `b94e7ba`). See D2 for what remains.

- Found: 2026-11-27, build round 1, branch `factory/086-u1-74-m29-adapter`
  merged with `origin/main` at `03e04de` (after U0.0, PR #229).
- Owner: merger (U0.0 wiring; `Cargo.toml` and `Cargo.lock` are not U1.74
  owned paths). Escalated per spec Requirement 14.

### What is missing

U1.74 implements `toolaah_ports::AiAdapter` and times every step on
`toolaah_clock::Clock` / `FakeClock`. At `03e04de`:

- `toolaah-ai-adapter/Cargo.toml` lists only `axum`, `hyper`, `serde`,
  `serde_json`, `sha2` and `tokio` (plus dev `async-trait`, `mockall`).
- No `Cargo.toml` in the workspace depends on `toolaah-ports` or
  `toolaah-clock` (`grep -rl 'toolaah-ports\|toolaah-clock' --include=Cargo.toml .`
  finds only `contracts/ports/Cargo.toml` and `contracts/clock/Cargo.toml`).
- The root `Cargo.toml` still has `exclude = ["ops/model-check", "contracts"]`,
  with the comment "contracts/{ports,types,clock} build on their own until
  U0.0 moves them into `members`". `waves/W0/close.md` does not list this
  wiring.

So neither `src/chain/` nor `tests/chain/` can name the port, the DTOs or the
clock, and no test in spec Requirement 12 can compile.

### Lines needed (merger)

In `toolaah-ai-adapter/Cargo.toml`, `[dependencies]`:

```toml
toolaah-clock = { path = "../contracts/clock" }
toolaah-ports = { path = "../contracts/ports" }
```

Then refresh `Cargo.lock` (`cargo check --workspace --locked` runs in
`factory/checks.sh`). Moving `contracts/*` into workspace `members` instead is
also fine.

Checked on Linux by adding the two lines temporarily (then reverted with
`git checkout -- toolaah-ai-adapter/Cargo.toml Cargo.lock`):

```
$ cargo check -p toolaah-ai-adapter
warning: `toolaah-ai-adapter` (manifest) generated 3 warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 2m 22s
```

### Effect on U1.74

No `Cargo.toml` was edited. Round 1 stopped here; round 2 built the chain
after CR-002 landed.

## D2: `toolaah_clock::FakeClock` is not reachable from `toolaah-ai-adapter`

- Found: 2026-11-28, build round 2, branch merged with `origin/main` at
  `b94e7ba` (after CR-002).
- Owner: merger. Not blocking; no `Cargo.toml` edited (spec Requirement 14,
  feedback-1). Still open after merging `origin/main` at `7b4b74c`.

After CR-002 the crate depends on `toolaah-ports` (which re-exports
`Clock`, `Mono`, `UtcTime`, `IstDate`) but not on `toolaah-clock`, so
`toolaah_clock::FakeClock` and `toolaah_clock::Sleep` cannot be named.
`src/chain/` needs only the re-exported `Clock` and `Mono`. The chain test
target therefore carries a private `FakeClock` in
`toolaah-ai-adapter/tests/chain/support.rs` with the same semantics
(monotonic starts at zero, moves only on `advance`, which wakes due sleepers).

If the shared `FakeClock` is wanted instead, the merger adds to
`[dev-dependencies]` in `toolaah-ai-adapter/Cargo.toml`:

```toml
toolaah-clock = { workspace = true }
```

and the test support switches to `toolaah_clock::FakeClock`.

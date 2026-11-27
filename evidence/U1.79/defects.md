# U1.79 defects and gaps

Recorded 2026-11-27 against `origin/main` = `03e04de` (merge of PR #229, U0.0
W0 integrator). U1.79 is blocked on item 1 and escalated to the merger. No
`Cargo.toml`, `Cargo.lock`, `contracts/**` or sibling module was edited.

## 1. Dependency gap: `toolaah-ports` and `toolaah-clock` not wired (blocker)

U1.79 `depends_on: U0.0`. Issue #2 (U0.0) is closed, but the crate still cannot
use the contract types the spec requires (`ExtractRequest`, `ChainStep`,
`AttemptOutcome` from `toolaah_ports`; `Clock`, `Mono`, `FakeClock` from
`toolaah_clock`):

- Root `Cargo.toml` still has `exclude = ["ops/model-check", "contracts"]`, so
  `contracts/ports` and `contracts/clock` are not workspace members.
- `toolaah-ai-adapter/Cargo.toml` lists only `axum`, `hyper`, `serde`,
  `serde_json`, `sha2`, `tokio` (dev: `async-trait`, `mockall`).

Proof:

```
$ cargo tree -p toolaah-ai-adapter --depth 1 -e normal,dev
toolaah-ai-adapter v0.1.0 (.../toolaah-ai-adapter)
├── axum v0.8.9
├── hyper v1.13.0
├── serde v1.0.229
├── serde_json v1.0.154
├── sha2 v0.11.2
└── tokio v1.54.1
[dev-dependencies]
├── async-trait v0.1.92 (proc-macro)
└── mockall v0.15.0
```

Missing lines (owner M00 / merger, CR per `04-lld/02-shared-files.md` rows 7-8):

`toolaah-ai-adapter/Cargo.toml`, `[dependencies]`:

```toml
toolaah-ports = { workspace = true }
toolaah-clock = { workspace = true }
```

Root `Cargo.toml`, `[workspace.dependencies]` (or the equivalent path
dependencies if `contracts` stays excluded from `members`):

```toml
toolaah-ports = { path = "contracts/ports" }
toolaah-clock = { path = "contracts/clock" }
```

plus moving `contracts/{ports,types,clock}` into `members` (and out of
`exclude`) as the root `Cargo.toml` comment says U0.0 would, and the matching
`Cargo.lock` update.

Per spec Requirement 15, U1.79 does not ship local copies of
`AttemptOutcome`, `ExtractRequest` or `Clock`. The tests cannot compile
without `toolaah_clock::FakeClock`, so no RED run is recorded yet. U1.79
resumes once the lines above are on `main`.

## 2. `Role` has no `test` variant

`contracts/ports/src/dto.rs` line 251 `Role` has only `Primary`, `Standby`
and `Wa`. `03-hld-test.md` §3 says the mock provider is allowed only under
role `test`. U1.79's role gate therefore takes a plain `is_test_role: bool`
and does not depend on `Role`. The start-up wiring unit (W2,
`04-lld/02-w2-core-bin.md` step 7) must map its role to `is_test_role`, or a
CR via M00 must add the variant.

## 3. Chain trait not yet available

`toolaah-ai-adapter/src/chain/mod.rs` on `main` is still the U0.9 stub
(`//! Stub created by U0.9; owned by U1.74.`). U1.74 has not merged a
provider trait, so U1.79 will define its local seam in `src/mock/` (spec
Requirement 3) and not implement a chain trait.

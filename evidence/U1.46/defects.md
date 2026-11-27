# U1.46 defects (send back to merger)

## Missing crate dependencies (U0.0 prerequisite)

Checked on `origin/main` at 03e04de (after U0.0 #229 merged), 2026-11-27.

`crates/toolaah-outbox/Cargo.toml` has only `tokio` (deps) and `async-trait`,
`mockall` (dev-deps). `cargo tree -p toolaah-outbox --depth 1`:

```
toolaah-outbox v0.1.0
└── tokio v1.54.1
[dev-dependencies]
├── async-trait v0.1.92 (proc-macro)
└── mockall v0.15.0
```

M21 implements `toolaah_ports::Outbox` and needs these, none of which are present:

- `toolaah-ports` (path `contracts/ports`), plus `features = ["mock"]` for dev/tests (`MockTx`)
- `toolaah-types` (path `contracts/types`) for `OutboxId`, `UtcTime`
- `toolaah-clock` (path `contracts/clock`) for `Clock`
- `serde_json` (already in `[workspace.dependencies]`) for payload validation

Also blocking: the root `Cargo.toml` still has `exclude = ["ops/model-check", "contracts"]`,
so the contract crates are not workspace members yet.

U1.46 owns only `crates/toolaah-outbox/src/queue/**`, `crates/toolaah-outbox/tests/queue/**`
and `evidence/U1.46/**`. The crate `Cargo.toml` and root `Cargo.toml` are M00 / merger files
(04-lld/02-shared-files.md §1), so U1.46 cannot add them. No code was written.

Ask: merger adds the four dependencies above to `crates/toolaah-outbox/Cargo.toml` (and
brings `contracts/*` into the workspace if needed), then U1.46 is re-run.

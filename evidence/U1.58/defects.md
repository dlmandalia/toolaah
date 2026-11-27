# U1.58 defects / send-back

## D1: `toolaah-wa-flow` does not depend on `toolaah-ports` (send back to merger)

- Date: 2026-11-27
- Checked at: `origin/main` = `03e04de` (after #229, U0.0 W0 wave-close, merged)
- Rule: spec requirement 2 (prerequisite gate); `04-lld/02-shared-files.md` line 8 ("No `[dependencies]` change without CR").

`crates/toolaah-wa-flow/Cargo.toml` on `origin/main`:

```toml
[dependencies]
tokio = { workspace = true }

[dev-dependencies]
async-trait = { workspace = true }
mockall = { workspace = true }
```

`git grep -n "toolaah-ports" origin/main -- 'crates/*/Cargo.toml' Cargo.toml` prints nothing.
U1.58 needs `WaInbound`, `Intent`, `Trade`, `TradePatch`, `DocVersion`, `Error`,
`TradeService`, `AliasMatcher` and `Notify` from `toolaah-ports`, and the
`MockTradeService` / `MockAliasMatcher` / `MockNotify` mocks for its tests.

### Needed from the merger (U0.0 or a CR)

In `crates/toolaah-wa-flow/Cargo.toml`:

```toml
[dependencies]
toolaah-ports = { path = "../../contracts/ports" }

[dev-dependencies]
toolaah-ports = { path = "../../contracts/ports", features = ["mock"] }
```

(or the workspace-dependency equivalent), plus the matching `Cargo.lock` update.
Both files are outside U1.58's `owned_paths`, so the builder did not edit them.
No code was written for U1.58; the job resumes once the dependency is on `main`.

# U1.49 defects

## D1: `toolaah-notify` does not enable `toolaah-ports/mock` (manifest gap, for the merger)

- **Found:** after CR-002 (PR #246), `crates/toolaah-notify/Cargo.toml` has `toolaah-ports` and `toolaah-types` as normal dependencies, but no `toolaah-ports = { workspace = true, features = ["mock"] }` under `[dev-dependencies]`. So `toolaah_ports::MockNotify` does not exist under `cargo nextest run -p toolaah-notify`.
- **Interim (this PR):** as spec Requirement 13 allows, `confirm_implements_port_against_mock` (`crates/toolaah-notify/tests/confirm/port.rs`) binds `confirmation` to `fn(&Trade) -> Result<String, Error>` and `group_note` to `fn(ErrorCode) -> Result<String, Error>`, the `Notify` port method types, and checks the bound fns against direct calls for one buy, one sell and every `ErrorCode::ALL`. The mock path is waiting for the `Cargo.toml` change.
- **Ask:** the merger may add the `mock` dev-dependency to `crates/toolaah-notify/Cargo.toml` (outside U1.49's owned paths). The test can then build a `MockNotify` whose `expect_confirmation` / `expect_group_note` delegate to these fns.

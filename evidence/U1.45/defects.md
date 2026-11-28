# U1.45 defects

## D1: no `contact` ask kind (needs an M00 ruling)

- **Found:** `ask.kind` CHECK in `contracts/sql/0005_ask.sql` and `AskKind` in `contracts/ports/src/dto.rs` allow only `alias, merge, gst, unit, ambiguous, do, file, dup`. The FR-75 "Give me a contact number" ask has no kind of its own.
- **Interim (this PR):** `open_contact_ask` takes the `AskKind` from the caller (the kind of the flow that needs the number, for example `file` for an FR-117 file send), and the ask payload carries `"contact":true` with the text, `party_id` and `booking_id`. No kind, migration or DTO change is made (schema frozen in W1).
- **Ask:** M00 to rule on a CR that adds `contact` to `ask.kind` (`contracts/sql/`) and `AskKind` (`contracts/ports/src/dto.rs`). If accepted, callers pass `AskKind::Contact` and the payload marker can stay or go.

## D2: `toolaah-asks` does not enable `toolaah-ports/mock` (manifest gap, for the merger)

- **Found:** after CR-002/CR-003, `crates/toolaah-asks/Cargo.toml` has `toolaah-ports` as a normal dependency but not `toolaah-ports = { workspace = true, features = ["mock"] }` under `[dev-dependencies]`, unlike most crates. So `toolaah_ports::MockAsks` / `MockPartyService` do not exist under `cargo nextest run -p toolaah-asks`.
- **Interim (this PR):** `tests/contact_ask/main.rs` declares `MockAsks` and `MockPartyService` with `mockall::mock!` (mockall is already a dev-dep), with the port signatures copied from `contracts/ports/src/service.rs`. This is test-only; `src/` has no `impl Asks for` / `impl PartyService for`.
- **Ask:** the merger may add the `mock` dev-dependency to `crates/toolaah-asks/Cargo.toml` (outside U1.45's owned paths); the local mocks can then be swapped for the `automock` ones.

# U2.60 defects: follow-ups outside the owned paths (2026-12-05)

U2.60 owns only `crates/toolaah-wa-parse/src/extra_short_settlement/**`, its test directory,
`crates/toolaah-core-bin/src/wire/extra_short_settlement.rs`, its test file and `evidence/U2.60/**`.
These three follow-ups need files outside those paths.

## D1: 2029 is not in `contracts/errors.toml` / `ErrorCode` (CR)

`contracts/ports/src/error.rs` `ErrorCode` has no 2014-2030 annex codes. 2029
`EXTRA_SHORT_SETTLEMENT_INVALID` (HTTP 400, not retryable; 04-lld/00-error-codes-2 line 21) lives as
local constants `CODE_NUM`, `CODE` and `HTTP_STATUS` in
`crates/toolaah-wa-parse/src/extra_short_settlement/mod.rs`, and there is no
`From<ExtraShortSettlementErr> for toolaah_ports::Error`. A CR adds
`ExtraShortSettlementInvalid = 2029` to `contracts/errors.toml` and `ErrorCode` (and the OpenAPI
error list); the local constants and the static `PROBLEM_BODY` can then map through the shared
problem mapping.

## D2: `#[path]` include instead of a `toolaah-wa-parse` dependency (CR)

`toolaah-core-bin` does not depend on `toolaah-wa-parse`, and a `[dependencies]` change needs a CR
(04-lld/02-shared-files.md). `wire/extra_short_settlement.rs` therefore compiles the parser source
in place with
`#[path = "../../../toolaah-wa-parse/src/extra_short_settlement/mod.rs"] pub mod parse;`.
A CR adds `toolaah-wa-parse = { workspace = true }` to `crates/toolaah-core-bin/Cargo.toml` and
replaces the include with `use toolaah_wa_parse::extra_short_settlement as parse;`.

## D3: `check` is not on a route

`wire::extra_short_settlement::check(text)` returns the parsed settlement or the 400 problem+json
2029 response, but no axum route calls it and the file has no `wire(b, d)` fn (the U0.9 seed
`wire` applies). Registering it needs the U2.01 `StateBuilder` route slot for FR-162 text and the
2014-2030 problem mapping (D1); hooking the parser into `WaParse::parse` / M18 commits is the wave
integrator's job.

## Note: ORDER 70 is shared

`wire/contacts.rs` (U2.45) also has `//! ORDER: 70`, which landed after the spec was written. The
registry breaks the tie by file name (`contacts` before `extra_short_settlement`); this wire sets
no port slot, so the order has no effect.

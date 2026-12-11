# U2.49 defects found at build time (2026-12-05, base origin/main 7b595ae)

Each item is outside U2.49's `owned_paths`; it is recorded here for the merger, not fixed.

## Present on main (no defect)
- CR-031 hook `toolaah-wa-bridge/src/outbox_send/booking_send_hook.ts` is on main. The
  ATTEMPTING-before-GOWA test (`send_log ATTEMPTING is written and datasynced before the GOWA call
  on every booking send`) and the kill-after-phase tests drive the real `sendBookingPost` and
  `replayBookingSends` with a real `SendLog` on a recording fs. No real-hook run is pending.
- U2.46 features: `crates/toolaah-core-bin/Cargo.toml` has `[features] gowa-prod = []` and
  `fake-transport = []`.
- U2.46 `build:prod`: `toolaah-wa-bridge/package.json` has it.

## D1. No `compile_error!` for `gowa-prod` + `fake-transport` (no owner)
No file in `crates/toolaah-core-bin/src` holds
`#[cfg(all(feature = "gowa-prod", feature = "fake-transport"))] compile_error!(...)`, and the LLD
gives that line no owner. `cargo check -p toolaah-core-bin --features gowa-prod,fake-transport`
therefore succeeds, so `cargo test -p toolaah-core-bin --test env_guard -- --ignored` is red
(`--features gowa-prod,fake-transport must not build`; see both evidence logs). It turns green
once someone who owns `crates/toolaah-core-bin/src/**` adds the line.

## D2. CR-031 does not call `refetchDecision` before `attempting`
`sendBookingPost` goes straight to `log.attempting`. A re-fetched `booking_post` row whose
`(idem_key, att)` is already logged gets `Corrupt` from `attempting`, and the hook maps every
`attempting` refusal to `/fail {class:'local_log'}`. The owner of `outbox_send/**` (U1.85) must
call `log.refetchDecision({idem_key, att})` first and map `skip` to its `restart` action
(`unknown` -> POST `/unknown`, `ack` -> re-POST `/ack` with `wa_msg_id`, `none` -> nothing).
A skipped row must **never** become `/fail local_log` and never reach GOWA. The test
`send_log a re-fetched logged booking item makes 0 GOWA calls` shows the expected caller.
(`createBookingPort`'s in-memory `started` set covers only the same process, not a restart.)

## D3. The hooks' loaders call `openSendLog()` with no arguments
Both `booking_send_hook.ts` `loadSendLog()` and `query_escalate_send_hook.ts` `loadSendLog()`
(and `toolaah-wa-bridge/README.md`) expect `openSendLog()` with no arguments to resolve to a
`SendLog`. This unit's opener is `openSendLog({data_dir, clock, fs?, platform?})` and resolves to
`Result<SendLog & {refetchDecision}, SendLogError>` (spec Requirement 1): the data dir and clock
must come from the bridge's config, which only the integrator has. Called with no options it
rejects, so both loaders return `undefined` and every `booking_post` / `query_escalate` row still
fails closed (no GOWA call). The existing tests `load_send_log_missing_module_returns_undefined`
and `loadSendLog_undefined_booking_row_does_not_call_gowa` stay green for that reason; their
"not on this branch" wording is now stale. The integrator (or U1.85) must open the log with
`openSendLog({data_dir, clock})`, unwrap the `Result`, and pass the `SendLog` to
`createBookingPort` / the query_escalate hook.

## D4. Rust toolchain on native Windows
The native Windows host has Node (`node.exe` v24) but no `cargo.exe`. The bridge commands in
`windows.log` ran natively on Windows (NTFS, `process.platform = win32`). The two `cargo test`
commands ran under WSL2 on the same PC, which the factory counts as the Windows host.

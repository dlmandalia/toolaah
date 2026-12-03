# CR-037 defects: missing dependencies (2026-12-04)

## D1: U2.52 `invoice/mod.rs` and `tests/invoice/main.rs` are not on main

`crates/toolaah-docs/src/invoice/mod.rs` and `crates/toolaah-docs/tests/invoice/main.rs` do not
exist on `origin/main` (checked at `23e99b2`); U2.52 (job 228, issue #397) is still prestaged.
Per the spec, CR-037 does not create them. Until they land:

- `src/invoice/extra_billed_event_hook.rs` is not compiled into `toolaah-docs`.
- The `invoice` test binary does not exist, so `cargo test -p toolaah-docs --test invoice` cannot run
  on this branch alone.

When U2.52 lands, add exactly these lines (nothing else in U2.52's files changes):

`crates/toolaah-docs/src/invoice/mod.rs`:

```rust
mod extra_billed_event_hook;
pub use extra_billed_event_hook::*;
```

`crates/toolaah-docs/tests/invoice/main.rs`:

```rust
mod extra_billed_event_hook;
```

The test file needs `#![allow(clippy::result_large_err)]` at the binary root, as in
`tests/series/main.rs`; U2.52's `main.rs` is expected to carry it.

`linux.log` and `windows.log` were run with an uncommitted scaffold holding only those lines.

## D2: `contracts/sql/lock_order.txt` has no `invoice` slot

`lock_order.txt` on main has 13 slots and no `invoice`. U2.50's 22-slot list adds it between
`doc_version` and `series`. Until that lands, `invoice_extra_billed_lock_order` fails with
``lock_order.txt has no slot `invoice` (M3 WA arm)``. With `invoice` inserted after `doc_version`
locally (reverted afterwards), the test passes: run 2 in `linux.log` and `windows.log`.

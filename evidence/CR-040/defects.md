# CR-040 defects and rescope (2026-12-04)

## D1: intake rescope, no SQL or DB-backed test in this CR

Issue #436 asked for the A27 SQL (`UPDATE msg_claim ... FROM unnest($1::text[], $2::int[])`,
`SET LOCAL lock_timeout = '1s'`) and DB-backed tests on `compose.test.yml`. `toolaah-idem` has no
database code today: `IdemService` runs over the `ClaimStore` seam and only `MemStore` implements it
(evidence/U1.4/defects.md). Intake rescoped CR-040 to:

- the additive port method `Idem::release_own(&self, pairs: &[(String, i32)]) -> Result<(), Error>`;
- one batched `ClaimStore::release_own(pairs, now) -> Result<u64, StoreError>`, implemented in
  `MemStore` under its single lock (owner-checked: IN_PROGRESS and matching `attempt_id`, sets
  `lease_until = now`, nothing else);
- `IdemService::release_own`: empty batch is a no-op with no store call, every key checked with
  `parse_key` first, then exactly one store call; errors map through `From<StoreError> for Error`.

The A27 SQL, `lock_timeout 1 s` and the skip of rows locked by a detached COMMIT are recorded on
the `ClaimStore::release_own` doc comment for the later binding.

Belongs to later work:

- the Postgres `ClaimStore` binding, with the A27 statement and its own short txn;
- the `tests/shutdown.rs` SQL fence test and the core-bin shutdown wiring (pair collection, the
  64-pair cap, the call after the COMMIT wait): U2.01 (#140).

## D2: Windows host has no Rust toolchain

As in evidence/U1.4/windows.log, `cargo` is not installed on the Windows host, so `windows.log`
runs the same command in WSL2 launched from Windows PowerShell (WINDOWS-GAP).

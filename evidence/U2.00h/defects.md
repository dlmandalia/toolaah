# U2.00h defects: M17 Postgres stores and `VaultDelivery` adapter

Base: origin/main d92d023 (U2.00p merged: `sqlx` optional, feature `postgres`, dev-deps
`toolaah-ports` (`mock`) and `tokio`). U2.00h adds `crates/toolaah-vault/src/pg/` (`PgVaultStore`,
`PgVaultLookup`, `PgVaultDelivery`) and its DB-backed tests in `crates/toolaah-vault/tests/pg/`.
Nothing outside the three owned paths changed; each gap below is a record, not an edit.

| # | Gap | Owner |
|---|---|---|
| a | `VaultStore` (`src/vaults/mod.rs`) is a sync trait and `toolaah-vault` has no runtime normal dependency (`tokio` is a dev-dep only), so `PgVaultStore` offers `list` / `get` / `insert` as `async` inherent methods and does not `impl VaultStore`. Blocking on a sqlx future in a sync fn inside the runtime can deadlock, so no bridge was written. `Vaults<S, T>` cannot run on Postgres until the trait becomes async (CR via M17) or core-bin adds a bridge. | U2.00z / M17 |
| b | `VaultDelivery` (M17) now has an impl: `toolaah_vault::pg::PgVaultDelivery::new(pool, email, whatsapp, manual)`. It still needs wiring in `crates/toolaah-core-bin/src/wire/docs.rs` with the real SMTP, WhatsApp (wa-bridge outbox) and manual `PackSender`s. That closes the M17 part of `evidence/U2.06/defects.md` row 1. | U2.00z |
| c | Stale doc comments: `src/vaults/mod.rs` ("The Postgres `VaultStore` and the `/vaults` routes are W2 wiring") and `src/delivery/mod.rs` ("The integrator (W2, U2.06) wires the lookup to Postgres `vault` ... and writes the one-line `impl VaultDelivery`"). The lookup and the adapter now live in `src/pg/`. | U2.00z / doc-drift |
| d | The issue's "version/lock conflict path" test does not apply: neither `VaultStore` nor `VaultLookup` updates a row, `vault` has no unique key besides `id`, and `vault` is not in `contracts/sql/lock_order.txt`. Stated in `tests/pg/main.rs`. | none (information) |
| e | U2.00p manifest: no gap found. `sqlx` (optional, feature `postgres`), dev-deps `tokio` and `toolaah-ports` (`mock`) were enough; the runtime `sqlx::query` API covers every statement without the `json` feature (`method_cfg::text`, `->>'to'`, `->>'chat'`). | U2.00p / M00 (information) |

## Notes

- Error map (`src/pg/error.rs`): `PoolTimedOut` and `55P03` are `BUSY`, `40001` and `40P01` are
  `RETRY_EXHAUSTED`, the rest `INTERNAL`, with a fixed detail (`vault db: busy` / `conflict` /
  `failed`). The sqlx message, SQL text and bound values never reach the detail, because
  `Delivery` and `Vaults` copy the cause's detail into their own errors.
- No `40P01` retry and no `lock_timeout`: each call is one autocommit statement on a table outside
  the lock order.

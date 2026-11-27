# toolaah-ports

M00 ports: one public trait per module M01-M36, named after the "public contract (port)" column
of `03-hld-modules.md` §2, the DTOs their methods use, and `mockall` mocks (`MockDb`,
`MockLedger`, ...) behind the feature `mock`. `MODULE_PORTS` maps each module id to its trait
name(s). M37 (core-bin) has no port.

- Service traits are `Send + Sync` and object-safe, so `Arc<dyn Port>` works (`AppState`,
  `04-lld/02-w2-core-bin.md` §1). Async methods are boxed by `async_trait` (A28). They return
  `Result<T, Error>`.
- Pure traits (`Pricing`, `Tax`, `AllocEngine`, `Render`, `WaParse`, `Ingest`) are synchronous and
  return `Copy` error enums with no heap payload (`PricingErr`, `TaxErr`, `SolveErr`, `RenderErr`,
  `ParseErr`, `IngestErr`). There is no `From<ModErr> for Error`; each W1 crate owns its mapping.
- `M25 Api`, `M30 Prompts`, `M32 Ui`, `M33 Deploy`, `M34 Ops`, `M36 E2e` are marker traits with no
  methods: their HLD column names nothing Rust-callable.
- `Db::tx()` returns an opaque `Box<dyn Tx>`; no `sqlx` type crosses a port. Ports that write in
  the caller's transaction take `&mut Box<dyn Tx>`.
- `Clock`, `UtcTime`, `IstDate`, `Mono` are re-exported from `toolaah-clock`, not redefined.
- Every public DTO struct and enum is `#[non_exhaustive]`; builders use `new(...)` or `Default`.
  JSON-object fields (event `before`/`after`, setting `value`, extract `input`/`ctx`) are JSON text.

Design sources: `03-hld-modules.md` §1, §2; `04-lld/00-error-codes.md` §1, §2;
`04-lld/01-budgets-pure.md`; `04-lld/01-budgets-core.md`; `04-lld/00-contracts-api.md` §3, §4;
`04-lld/00-claim-state.md`; `03-hld-channels.md` §1-§4; `contracts/openapi/**`,
`contracts/schemas/*.json`, `contracts/sql/*.sql`, `contracts/errors.toml`.

## Error type

`Error { code: ErrorCode, detail: Cow<'static, str>, fields: SmallVec<[FieldErr; 4]>, ask_id:
Option<AskId> }` and `ErrorCode` (`#[repr(u16)] #[non_exhaustive]`, one variant per
`contracts/errors.toml` entry, discriminant = `num`) live here because `toolaah_types::Error` is not
on `main`. A later CR may move them to `toolaah-types` and leave a re-export here. The test
`error_codes_match_errors_toml` keeps `ErrorCode` in step with `errors.toml`.

The fixed `Error` shape is at least 256 bytes, so `clippy::result_large_err` fires on sync service
methods and on mockall expectations. `src/service.rs` allows it for that module only. Test code that
builds `returning(|| Err(...))` closures needs the same allow.

## Test

```
cargo test --manifest-path contracts/ports/Cargo.toml
cargo test --manifest-path contracts/ports/Cargo.toml --features mock
cargo clippy --manifest-path contracts/ports/Cargo.toml --all-targets --features mock -- -D warnings
cargo clippy --manifest-path contracts/ports/Cargo.toml --all-targets -- -D warnings
```

`tests/ports.rs` reads `03-hld-modules.md` (every module has a trait) and `contracts/errors.toml`
(error codes match).

## Constraints

Stand-alone crate: no `workspace = true` keys, edition 2024, `publish = false`. Dependencies are
the path crates `toolaah-types` and `toolaah-clock`, plus `async-trait`, `smallvec` and optional
`mockall`, at the version strings in the root `[workspace.dependencies]`. No float types, and no
`sqlx`, `axum` or other I/O crate types in any signature.

## U0.0/U0.9 handover

Add `contracts/ports` (with `contracts/types` and `contracts/clock`) to the root workspace
`members` and drop `contracts` from `exclude`. After that,
`cargo nextest run --workspace -E 'test(/ports/)'` selects these tests (every test path is
`ports::<name>`).

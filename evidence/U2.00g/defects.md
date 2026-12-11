# U2.00g defects: gaps outside the owned paths

Base: origin/main d92d023. Owned paths: `crates/toolaah-docs/src/pg/**`, `crates/toolaah-docs/tests/pg/**`,
`evidence/U2.00g/**`. Nothing outside them was edited.

| # | Gap | What is missing | Owner | Effect here |
|---|---|---|---|---|
| D-1 | `ExtraBilledStore` is not compiled | `crates/toolaah-docs/src/invoice/` has no `mod.rs` on main (U2.52 not merged; already logged as CR-037 defects D1). The registry only picks up `src/<dir>/mod.rs`, so `toolaah_docs::invoice` and the `ExtraBilledStore` trait do not exist in the crate, and no type can implement it. | U2.52 (job 228, #397), then U2.00z | `PgExtraBilledStore::append_event` is an inherent method with the trait method's exact signature and body (one `Ledger::append`, result unchanged). Its tests call the inherent method. |

## Closing D-1

When U2.52 adds `src/invoice/mod.rs`, add this to `crates/toolaah-docs/src/pg/extra_billed.rs` and
drop the D-1 sentence from the type doc:

```rust
impl crate::invoice::ExtraBilledStore for PgExtraBilledStore {
    async fn append_event(&self, tx: &mut Box<dyn Tx>, event: NewEvent) -> Result<EventSeq, Error> {
        PgExtraBilledStore::append_event(self, tx, event).await
    }
}
```

Then `tests/pg/extra_billed.rs` can import the trait and call it through `ExtraBilledStore`.

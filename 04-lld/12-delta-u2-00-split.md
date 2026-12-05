# LLD W2: U2.00 split into per-module Postgres jobs + thin integrator (G4 delta) v0.1, 04-12-26
Lakshmana (decider for Dipen), 04-12 18:01 IST. Sources: 02-w2-wiring §1-2, 02-shared-files §1 and §5.2, crate comments "belongs to U2.00" (core-bin `wire/stock_alloc.rs`, `wire/trades.rs`, `workers/{outbox,reallot,holding,scheduler}.rs`), gates.md 04-12 13:50 watch item. Issue #139 keeps the id **U2.00** (merger / wave close, `waves/W2/**`) and now depends on **U2.00z**; U3.xx still depend on U2.00.

## 1 Why split
The old U2.00 scope grew to the Db-backed service impls and stores of ten modules plus the Postgres outbox, core-bin wiring and e2e: one job, one worktree, one round budget. Split so each module is one small job with disjoint paths and its own gate, and so ten jobs can run in parallel.

## 2 Units
Every U2.00a-j owns only `crates/<crate>/src/pg/**`, `crates/<crate>/tests/pg/**`, `evidence/<id>/**`. `pg/` is a `#![cfg(feature = "postgres")]` module registered by the crate's `build.rs` (no `lib.rs` edit). Real tables only (`contracts/sql/`), no migration, no new error code, lock order per 00-contracts-db-ledger §3.
|id|module / crate|Postgres impls of|port adapter|depends_on|also waits for|
|---|---|---|---|---|---|
|U2.00p|M00 manifests, LLD|n/a: optional `sqlx` dep + `postgres` feature in 9 crates, Cargo.lock edges, this file|n/a|none|CR-047 #485 (Cargo.lock)|
|U2.00a|M05 toolaah-party|PartyStore, ContactStore, NumberStore, SendSwitchStore|PartyService|U2.00p, U2.04|none|
|U2.00b|M09 toolaah-trade|CreateStore, CutStore, FixCancelStore, TotalMoreStore|TradeService|U2.00p, U2.04|none|
|U2.00c|M10 toolaah-stock|ReceiptStore, DupBarStore|StockService (incl. `patch_bar`)|U2.00p, U2.05|CR-049|
|U2.00d|M12 toolaah-alloc|CommitStore, PathBStore, ReallotStore, FutureGateStore|AllocService (incl. `impact`)|U2.00p, U2.05|CR-049, CR-048 #487|
|U2.00e|M13 toolaah-excess|ExcessStore|none (ExcessLedgerService exists)|U2.00p, U2.05|none|
|U2.00f|M16 toolaah-do|DoStore, ApproveStore, DoFactsLookup|DoService|U2.00p, U2.06|none|
|U2.00g|M14 toolaah-docs|Storage, SeriesStore, ExtraBilledStore|Series (DocStore exists)|U2.00p, U2.06|none|
|U2.00h|M17 toolaah-vault|VaultStore, VaultLookup|VaultDelivery (TemplateRepo exists)|U2.00p, U2.06|none|
|U2.00i|M18 toolaah-delivery|HandoverStore, ExtraShortStore, FenceStore|DeliveryService|U2.00p, U2.06|none|
|U2.00j|M21 toolaah-outbox|OutboxStore, HandoffStore (from `PgDb::outbox()`)|none (Queue exists)|U2.00p, U2.02, U2.08|none|
|U2.00z|M00 core-bin (thin integrator)|n/a|n/a|U2.00a-j, U2.02, U2.04-U2.09, U2.28, U2.45, U2.46, U2.48, U2.49, U2.53 (every unit that owns core-bin `wire/**`, `tests/**` or `Cargo.toml`)|CR-045 #470, CR-047 #485 (both edit core-bin)|
M07 pricing and M08 tax need no unit: `price()` is pure and `TaxCalc` already implements `Tax`.

## 3 U2.00z (core-bin only, no store or service logic)
`wire/*.rs` build each adapter from `Deps` and set its slot; `workers/{outbox,reallot,holding,scheduler}.rs` move from idle `spawn` to `spawn_with` (queue from `PgDb::outbox()`; Postgres `HoldingStore` lives here, it is a core-bin trait; asset-GC owner); remove `#[ignore]` from `tests/wire_*.rs` tests ignored only for a missing impl (§5.2 of 02-shared-files); `tests/e2e/**` under core-bin only (repo-root `tests/e2e/**` stays holdout-writer's): boot on a fresh DB, receipt -> allotment -> DO -> handover.

## 4 Merge order
U2.00p first; U2.00a-j in any order once their wire unit is merged (disjoint crates); U2.00c and U2.00d after CR-049; U2.00d after CR-048; U2.00z after all of them; then #139 (merger: DAG order, full checks, `waves/W2/close.md`). Overlap check (factory `paths_overlap`, static-prefix rule): the 12 new units are pairwise disjoint; the only overlaps with other open jobs are U2.00p/CR-047 (Cargo.lock), U2.00d/CR-048 (`crates/toolaah-alloc/tests/**`), CR-049/CR-045 (`router.rs`, `routes/*`, `tests/**`) and U2.00z/the core-bin units listed above; each is ordered by `depends_on` or by the "also waits for" column.

## 5 Ordering note
Only U-ids can be `depends_on` (the factory matches titles `U<w>.<nn>[a-z]`). CR-049, CR-048 and CR-045/047 are ordered by `start-after.tsv` plus the running-job overlap hold, and by a precondition in each issue ("if not merged, stop: needs-info").

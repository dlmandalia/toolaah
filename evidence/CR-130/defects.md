# CR-130 defects: gaps left open by the M19 Postgres port impl

`toolaah-recon` now has `service::ReconService` (implements `toolaah_ports::Recon`) and, behind the
`postgres` feature, the read-only `pg::PgDayStore` and `pg::PgNightlyStore` plus
`ReconService::with_pg`. The rows below are what the frozen schema and the owned paths do not let
CR-130 build. The code does not guess any of them: each gap is either a constructor dependency, a
mirrored figure or an empty field, and the module docs point here.

| # | Gap | Table / column looked at | What CR-130 does | Owner |
|---|---|---|---|---|
| 1 | No `UploadReader` impl: the EOD file layout (PDF, xlsx or CSV columns) is not pinned. | `contracts/openapi` `paths/recon.yaml` (request body "EOD recon input, per HLD"); no parser crate in the workspace | The reader is a constructor argument of `ReconService::new` / `with_pg`. Tests use a fake reader. | M00 (pin the EOD layout), then the M19 / ingest owner |
| 2 | No receipt recorded bar count or total weight. | `receipt (id, trade_id, received_at, packing_list_asset, …)` in `contracts/sql/0003`; the only later change to `receipt` is the `packing_list_asset` foreign key in 0004 | `PgNightlyStore::lots_after` sets `recorded_count` / `recorded_weight` to the `bar` figures, so the FR-81 count and weight comparison cannot fail; only the seq 1..n rule can. | M00 CR (columns) or a packing-list parse |
| 3 | No lot on `receipt`, so a received lot with no bars cannot be listed. | `receipt` in `contracts/sql/0003` (no `lot` column); `bar.lot` is the only lot column | `lots_after` lists lots from `bar` only. The `NightlyStore` trait doc still asks for "a lot that has a receipt record but no bars"; that case is not met. | M00 CR (`receipt.lot`) |
| 4 | No per-line amount for a per-trade invoice line. | `invoice_line (invoice_id, trade_id, net_id, rate_paise, amount_p)` in `contracts/sql/0215`: a per-trade line has only `rate_paise`; only a net line has `amount_p` | `EodRow.lines` is empty for every DB row. A file row with lines gets `Altered … lines` on a matched document (moot until row 1 lands). No `rate × weight` is invented. | M00 / M14 (per-line amount), with row 1 |
| 5 | DO party, qty and total exist only through the linked invoice. | `doc (kind, number, delivery_date, current_ver)` and `doc_version (state, snapshot, created_at)` in `contracts/sql/0004`; the DO snapshot holds only `kind, vault_id, invoice_no, trades[]`; `doc.delivery_date` is not written for DOs | `party`, `qty`, `total` come from the live invoice with `is_current AND do_id = doc.id` (one by `contracts/sql/0221`). With none they are `""`, 0 and 0. The DO date is the IST date of its current version's `created_at`. | M16 / M00 if a DO needs its own figures |
| 6 | Not wired into core-bin or the `/v1/recon/eod` route. | `crates/toolaah-core-bin/Cargo.toml` (no `toolaah-recon`), `wire/admin.rs`, `toolaah-api` router (evidence/U2.07/defects.md rows 1 and 4) | Nothing outside `crates/toolaah-recon/` changed. `ReconService::with_pg(pool, sheet, reader)` is the constructor the wiring will call once row 1 gives it a reader. | merger / M00 CR (core-bin dependency), M25 (route) |

## Run-time evidence

The schema lines the rows name (`contracts/sql`, read-only for CR-130):

```text
$ grep -n "create table receipt" -A8 contracts/sql/0003_trade_stock_alloc.sql
40:create table receipt (
41-    id bigint generated always as identity primary key,
42-    trade_id bigint not null references trade (id),
43-    received_at timestamptz not null,
44-    packing_list_asset bytea null,
45-    version int not null default 1,
46-    created_at timestamptz not null default now(),
47-    updated_at timestamptz not null default now()
48-);
$ grep -n "CREATE TABLE invoice_line" -A9 contracts/sql/0215_net_ask_event_note.sql
87:CREATE TABLE invoice_line (
88-    id bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
89-    invoice_id bigint NOT NULL REFERENCES invoice (id),
90-    trade_id bigint NULL REFERENCES trade (id),
91-    net_id bigint NULL REFERENCES delivery_net (id),
92-    rate_paise bigint NULL CHECK (rate_paise > 0),
93-    amount_p bigint NULL,
94-    created_at timestamptz NOT NULL DEFAULT now(),
95-    CONSTRAINT invoice_line_trade_or_net_check CHECK (num_nonnulls(trade_id, net_id) = 1),
96-    CONSTRAINT invoice_line_rate_or_amount_check
$ grep -n "per HLD" contracts/openapi/paths/recon.yaml
21:            description: EOD recon input, per HLD. The DTO is defined in toolaah-ports.
```

The pg suite run against the test DB (`linux.log`) hits rows 2, 4 and 5:

```text
$ cargo test -p toolaah-recon --features postgres --locked   (TOOLAAH_REQUIRE_PG=1)
     Running tests/pg/main.rs (/home/dipen/.cargo-target/804/debug/build/toolaah-recon/20c88bb21c9eb6ea/out/pg-20c88bb21c9eb6ea)

running 5 tests
test day::r5_day_rows_current_invoices_and_live_dos ... ok
test day::r5_day_rows_bad_net_paise_is_internal ... ok
test nightly::r6_excess_after_ledger_against_live_allocations ... ok
test nightly::r6_lots_after_byte_order_cursor_limit ... ok
test port::r8d_with_pg_as_port_nightly_and_eod has been running for over 60 seconds
test port::r8d_with_pg_as_port_nightly_and_eod ... ok

test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 83.50s
```

- `port::r8d_with_pg_as_port_nightly_and_eod`: `nightly()` over the seeded DB flags lot `Z-GAP`
  as `recorded count=2 weight=602000; db count=2 weight=602000 seq=1..3`; the recorded figures
  mirror the bars (row 2), so the seq gap is the only lot rule that fires.
- `day::r5_day_rows_current_invoices_and_live_dos`: `DO-2` has no linked invoice and comes back
  with party `""`, qty 0 and total 0 (row 5), and every DB row has `lines = []` (row 4).
- Row 1: both the always-on suite (`tests/service`) and the pg port test pass a fake
  `UploadReader`, because no real one exists.

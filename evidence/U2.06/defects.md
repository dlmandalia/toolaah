# U2.06 defects: ports left unset and tests ignored

Ruling (feedback-1, Lakshmana for Dipen, 2026-12-04 13:45 IST): wire every real impl that exists,
skip the setter for the rest (Requirement 4), and `#[ignore = "<exact blocker>"]` each test that
needs an unmerged impl, an unmounted route or a missing Settings key. Base: origin/main 3649214.

`wire/docs.rs` sets `Render` (`toolaah_render::world::TypstRenderer`) and `TemplateStore`
(`toolaah_vault::templates::TemplateRepo`). The ports and routes below are not available to core-bin
on this base. Each stays unset: a mock in test mode, exit 4 in prod (02-w2-core-bin §1 step 7).

| # | Port / route / key | What is missing | Owner | Tests ignored |
|---|---|---|---|---|
| 1 | `DoService` (M16), `Series` (M14), `VaultDelivery` (M17), `DeliveryService` (M18) | No type in `src/` implements these ports. `DoIssuer`, `DoApprove`, `SeriesNumbers`, `Delivery`, `Handover` and `ExtraShort` are generic over store traits with no `Db`-backed store; only test adapters implement the ports. | U2.00 wave integrator (feedback-1 #2) | `wire_docs`, `AT_FR_25_a`, `AT_FR_26_a`, `AT_FR_79_a`, `AT_FR_99_a`, `wire_docs_do_delivery_smoke` |
| 2 | `DocStore` (M14) | `DocStoreImpl::new(storage: Arc<dyn Storage>, clock)` needs a `toolaah_docs::docstore::Storage`. The only `Storage` impl is `FakeStorage` in `crates/toolaah-docs/tests/docstore/fake.rs`. A `Db`-backed one cannot be written over the `Tx` port (it has only `execute` and `fetch_i64`, so chunk bytes cannot be read back), and writing it in core-bin would be a business/persistence adapter (feedback-1 #2). So `DocStoreImpl` is not wired, although feedback-1 #1 lists it. | U2.00 wave integrator (`Db`-backed `Storage`) | `wire_docs`, `AT_FR_26_a`, `AT_FR_99_a`, `wire_docs_do_delivery_smoke` |
| 3 | Routes `/v1/dos`, `/v1/dos/{id}/approve`, `/v1/docs/{id}/v/{n}/file`, `/v1/deliveries` | `toolaah_api::router::router` merges only `read::routes()` and `settings::routes()`, and `edge::AppState` carries only `Read`, `Settings`, `Db` and `Clock`. `routes/do.rs` and `routes/docs.rs` exist but are not mounted; no `/deliveries` route exists. | CR-045 (#470) | `wire_docs`, `AT_FR_25_a`, `AT_FR_26_a`, `AT_FR_79_a`, `AT_FR_99_a`, `wire_docs_do_delivery_smoke` |
| 4 | M04 DO-number format Settings key | `contracts/schemas/settings.schema.json` has no key for the DO-number format that U1.35 reads. Not invented here (spec Assumptions; feedback-1 #4). `AT_FR_100_a` asserts the default-format half and then fails with this blocker. | M00/M04 | `AT_FR_100_a` |
| 5 | Render fonts and template assets | `TypstRenderer::new(fonts, assets)` is built with no fonts and no assets: `Deps` has no font or asset source and wiring does no I/O, so text renders without glyphs until a source is added. | U2.00 / M00 (font and asset source in `Deps`) | none |
| 6 | `TemplateStore` data | `TemplateRepo` is the merged in-memory, append-only store; it starts empty at wire time (no DB read). Persisting templates to sql/0004 `template` is not in the M17 crate. | W1 M17 crate owner | none |
| 7 | `file` timeout class (60 s) | `toolaah-api/src/edge/deadline.rs` assigns the class per method: GET/HEAD 3 s, any other method `save` 1.5 s. There is no `file` class, so `GET /v1/docs/{id}/v/{n}/file` would get 3 s, not 60 s. The wire unit takes no class (Requirement 5). `/dos*` and `/deliveries` are POST, so they already get `save`. | W1 M25 `toolaah-api` edge (CR-045 #470 or a follow-up) | none |

## Notes

- Route timeout classes are assigned in `toolaah-api` edge, not passed by the wire unit; `wire`
  changes nothing there (row 7).
- The ignored tests start the app through the real `PgConnector` on a fresh test schema
  (`TOOLAAH_TEST_DB_URL`) and seed rows with raw SQL over sql/0001-0004. Without a test database
  they print `SKIP db` and return. When rows 1-4 close, run them with
  `cargo nextest run -p toolaah-core-bin --test wire_docs --run-ignored all` against a test database
  and check the seed SQL, the `POST /v1/deliveries` body (`{"allocations", "delivery_date"}`, from
  `DeliveryService::handover`; delivery.yaml leaves it to the ports DTO) and the DO-edit route
  (a second `POST /v1/dos` for the same trades after approve, per the spec Assumptions) against the
  merged impls.
- `wire_docs_sets_merged_impls` and `wire_docs_in_wire_all` run now: `Render` renders a PDF through
  the real `TypstRenderer`, `TemplateStore` answers 1003 from the empty `TemplateRepo`, the five
  unmerged ports and other units' slots stay unset, and `wire` makes no `Db` call (`MockDb` with no
  expectations).

# U2.54 defects and notes for the merger

Built to LLD `04-lld/10-delta-v053-{data,api,txn,layout,budgets}.md` **v0.5** under the 04-12 ruling (Lakshmana,
feedback-1). owned_paths follow the layout v0.5 U2.54 row. Each item below needs a file this unit does not own.

- **(a) `core-v1.yaml` paths entry.** `contracts/openapi/paths/pending_delivery.yaml` defines
  `/reports/pending-delivery` (`getPendingDeliveryReport`). The `paths` map in `contracts/openapi/core-v1.yaml`
  is M00-owned, so it needs a `$ref` to `./paths/pending_delivery.yaml#/~1reports~1pending-delivery` through the CR batch.
  The `Problem.code` enum there also needs `PENDING_DELIVERY_PARAM`, `PENDING_DELIVERY_ACTOR` and `STATEMENT_TIMEOUT`.
- **(b) `toolaah-core-bin` → `toolaah-read` dependency.** `crates/toolaah-core-bin/src/wire/pending_delivery.rs`
  exposes `PATH`, the `PendingDeliverySeam` trait and `router(seam)`. It needs a seam impl that calls
  `toolaah_read::pending_delivery::PendingDelivery::http(query, header_names, body)` and maps `ReportError`
  (`code_num`, `code`, `http_status`) to `PendingDeliveryError`. That impl needs `toolaah-read` in
  `crates/toolaah-core-bin/Cargo.toml`, and the router has to be merged into the app router (`toolaah-api` / `app.rs`).
  Neither is owned here.
- **(c) `toolaah-read` ↔ `toolaah-party` resolver adapter.** `toolaah_read::pending_delivery::ActorResolver<T>`
  hands the resolver the report transaction. The adapter wraps `&mut T` as a `toolaah_party::jid_lookup::JidReader`
  (using `ReportTx::party_ids_for_number` / `dest_class`), calls `resolve_actor` with a `DenialAudit`, and maps
  `ActorScope::Party(id)` → `Scope::Party(id.get())`, `AllParties` → `AllParties`, `Denied(_)` → `ReportError::Actor`,
  and a 57014 reader error → `ReportError::Timeout`. It needs a crate dependency between the two crates (or glue in core-bin).
- **(d) WA grammar call from `wire/wa.rs`.** The WA inbound path has to call
  `PendingDelivery::wa(resolver, text, sender_jid, chat_jid)` and render `WaReply::Help` (help text listing
  `ACCEPTED_TOKENS`) or `WaReply::Report` through M22 (U2.55). 3007 gets the WA retry text (U2.55).
- **(e) Error codes.** `toolaah_ports::ErrorCode` and `contracts/errors.toml` have no 2026, 2027, 2028 or 3007.
  This unit keeps 2026 / 2027 / 3007 in a module-local `ReportError`. The 2028 trigger raises SQLSTATE `P0001` with the
  message prefix `2028 TRADE_CLOSED_SHORT`; the immutability trigger raises `P0001` with `trg_trade_closed_short_immut`.
  `toolaah-db` maps `P0001` to `INTERNAL` today, so a shared-files CR has to add the codes and map the 2028 message
  to 409.
- **(f) In-memory mirrors of the pre-0209 pending rule.** `crates/toolaah-read/src/views/mem.rs` (U1.65) and
  `crates/toolaah-trade/src/create/delivery.rs` compute `qty - delivered` with no `GREATEST` clamp and no
  `short_closed_qty`. A settled short or an FR-55 extra reads differently there than in `trade_delivery_v`.
  The SQL readers (`v_pending`, `v_trade_position`) take `d.pending` / `d.status` and are correct (check_sql.sh R4).
- **(g) Adapters.** The Postgres `ReportStore` / `ReportTx` (run `BEGIN_SQL` + `STATEMENT_TIMEOUT_SQL` after `BEGIN`,
  map SQLSTATE 57014 to `StoreError::StatementTimeout`, roll back on drop) and the FR-2 audit sinks (`ReportAudit` for
  3007, `DenialAudit` for 2027) belong to the wave integrator. The audit sinks must not write through the READ ONLY
  transaction.
- **(h) Section and grand totals sum across commodities.** The LLD GROUPING SETS `(party_id, side)` and `(side)`
  are kept verbatim. They add pending across commodities within a section and within a side, which ADR-007 /
  data.md §3 ("do not add across commodities or units") may forbid. The JSON carries them. U2.55 or the approver
  decides whether to show them.
- **(i) 0210 ask kind.** `short_awaiting_decision` reads `ask.kind = 'carry_settle'`. The kind is only allowed once
  0210 (U2.56) widens the `ask.kind` CHECK; until then the flag is always false. check_sql.sh widens the CHECK in
  its throwaway database only.
- **(j) 2028 trigger scope.** `trade_closed_short_guard` fires BEFORE INSERT OR UPDATE on `allocation` and `receipt`
  (the tables with `trade_id`). `bar` has no `trade_id` and is reached through `receipt`. The M5 rule
  (writers hold trade FOR SHARE or FOR UPDATE before their first such write) is a writer obligation (U1.23 / CR-036, U3.30 lint).

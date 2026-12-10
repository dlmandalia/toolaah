# CR-116 defects and open items

Built to `spec.md` of job 352 (issue #740) as ruled in ADR-038 (WA claim key, PG stores, mount) and its
addendum A1 (Lakshmana 10-12 20:25 IST: `note.invoice_id`, and the DN pointer is the new invoice).
Each item says whether it is closed here or stays open after this PR.

- **(a) `msg_claim_id` int64 against the text `msg_claim.key` (contract-CR item, open).**
  `contracts/openapi/paths/invoice.yaml` gives the WA confirm body `msg_claim_id` as a bare int64, while
  `msg_claim.key` (`contracts/sql/0011_msg_claim.sql`) is a text primary key holding the WA message id
  (GOWA ids are hex, e.g. `3EB0A1B2C3D4`). Per ADR-038 Q1 the claim key is the `Idempotency-Key` header,
  byte for byte; `msg_claim_id` stays required and is parsed as an integer but is never used to find the
  claim. `wire_invoice_pg_claim_keyed_by_decimal_msg_claim_id_is_2025` shows a claim keyed by the
  decimal text of `msg_claim_id` does not satisfy the confirm. A contract CR should drop the field or
  make it the text key; not changed here.
- **(b) Closed by this PR, merger edits not owned here.** evidence/U2.53/defects.md D3 (the `InvoiceApi`
  half: `PgInvoiceApi` and the `/v1/invoices` mount; the `EscalateApi` half stays open) and D6 (the
  token is checked again inside the confirm's pair lock: `wire_invoice_pg_in_lock_token_recheck_is_2023_with_no_write`),
  and the `InvoiceApi` row of evidence/U2.00q/remaining.md. Both files are outside this job's owned
  paths; the merger closes the rows.
- **(c) WA confirm in a booted app stays 401 until `bridge_auth` is wired (#515, open).** `app.rs`
  mounts the invoice router with `api.bridge_auth` when it is set and otherwise with a `BridgeAuth`
  that refuses every bearer. On this base `bridge_auth` is always unset, so `POST /v1/wa/invoices/confirm`
  answers 401 / 1005 in the booted app, like every other `/wa/*` route. The WA path is proven on the
  in-process router with a test `BridgeAuth` (`wire_invoice_pg_wa_*`).
- **(d) Payload keys and outbox shapes chosen here (for the LLD owner, open).**
  - `InvoiceRow.net_paise` is `invoice.payload.net_paise` (JSON integer). On the confirm pair lock a
    missing or non-integer value fails closed with CHECK (400 / 2020, 0 writes); on `lock_received` /
    `share_received` it reads as 0 (those paths never use the amount).
  - `InvoiceRow.sheet_posted` is `payload.sheet_posted == true`; absent means `false`.
  - LKS outbox payload (`OUTBOX_NOTIFY_LKS`): `{"kind": "invoice_bind_needed", "invoice_id"}`,
    `{"kind": "invoice_bind_prompt", "token", "old_invoice_id", "new_invoice_id", "text"}` or
    `{"kind": "invoice_superseded", "old_invoice_id", "new_invoice_id"}`.
  - Sheet-mirror outbox payload (`OUTBOX_SHEET_MIRROR`): `{"old_invoice_id", "new_invoice_id"}`.
  - Event `version` is 1 (`InvoiceEvent` has none); actor text is `"<user>/<device_id>"` (UI) or the
    JID (WA); `msg_id` is the WA claim key on the WA confirm.
- **(e) evidence/U2.52/defects.md D1 and D2 are fixed here (ADR-038 A1).**
  - D1: `contracts/sql/0226_note_invoice_ref.sql` adds `note.invoice_id bigint null references invoice (id)`
    with a partial index. `NOTE_LOCK_BY_REF` (`invoice_id = old_invoice_id`) is unchanged and now runs on
    PostgreSQL. A DN with a NULL ref is never locked or adjusted (FR-153: identify by stored ref;
    `wire_invoice_pg_dn_without_a_stored_ref_is_not_touched`).
  - D2: `toolaah_notes::invoice_adjust::adjust` now passes `new_invoice_id` as `adjusted_in_invoice_id`
    (the invoice the DN is adjusted in), which is what 0208 T5b checks at COMMIT. `NOTE_ADJUST` and
    `NOTE_LOCK_BY_REF` text are unchanged, 0208 and the raw SQL tests are unchanged, and the
    `crates/toolaah-docs` copies needed no change (the value comes from the caller; nothing there
    encodes the old pointer). `wire_invoice_pg_ui_confirm_adjusts_the_dn_in_the_new_invoice` shows the
    DN ADJUSTED with the pointer on the new invoice and the COMMIT passing T5b.
  - The merger closes D1 and D2 in evidence/U2.52/defects.md (not owned here).
- **(f) Follow-up CR: stamp the DN's invoice ref at DN issue (open).** Nothing writes `note.invoice_id`
  yet, so on real data every DN has a NULL ref and the confirm adjusts none. The DN-issue path must stamp
  the invoice the DN is raised against. Out of scope here by the A1 ruling.
- **(g) Mounted `{id}` routes see two path params (fixed here).** `app.rs` mounts the invoice router
  with `route_service` at the full paths, so axum records the outer route's `{id}` and the inner
  router's `{id}` (`Path<String>` then fails with 500). The handlers take the last `id` param
  (`id_param`); `wire_invoice_mounted_id_routes_reach_the_port` boots the app and checks both `{id}` routes.
- **(h) The boot e2e needs the standby (environment, open).** `e2e_boot_flow` passes only against the
  compose test pair (`127.0.0.1:55432`, standby `vps`); on a single PG16 the receipt step is 503
  QUORUM_LOST, the same before and after this branch (evidence/CR-092/README.md excludes it from the gate
  for that reason). The run here uses the compose pair with the superuser credential from the
  git-ignored `tests/.secrets` (not shown).

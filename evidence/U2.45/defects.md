# U2.45 defects and notes for the merger

Built to spec requirements 5-10 and AC 1-10 under the 04-12 ruling (Lakshmana, feedback-1): CR-047 (#495) put
2011 `GATE_STILL_CLOSED` (409), 2012 `APPROVAL_REQUIRED` (400) and the `toolaah-settings` dep on main, so this unit
edits no error-code, gen or Cargo file. Each item below needs a file or API this unit does not own.

- **(a) Router mount.** `wire/contacts.rs` exposes `router(contacts_core, switch_core, auth)` and `wire/outbound.rs`
  exposes `router(settings, held, auth)`. Nothing merges them into the app router: `app.rs` serves
  `toolaah_api::router::router` only and `StateBuilder` has no router hook. Mounting needs an `app.rs` / `toolaah-api`
  change (not owned). When it lands, `toolaah-api`'s `/settings/{key}` route also matches `/settings/products` etc.;
  the specific routes must win or that generic route must skip these keys.
- **(b) Db-backed stores and the bridge `BridgeAuth`.** The routers are generic over U2.40's `ContactStore` and
  `SendSwitchStore`; no Postgres impl of either is a core-bin dependency, and core-bin has no `BridgeAuth` impl over
  the secret file. Both belong to the wave integrator (U2.00).
- **(c) U2.44 has no held-outbox list, release or drop API.** `toolaah_outbox::handoff` exports `Handoff::handoff`
  and `expire_held` only. The routes call the `HeldOutbox` seam in `wire/outbound.rs` (`list`, `release`, `drop_row`,
  one id per call). The impl must: list `HELD_GATED` / `HELD_EXPIRED` oldest first; on release, refuse with 2011 while
  the gate is CLOSED or the row's party switch is OFF, else write one FR-2 `outbox.released` event and set the row
  back to `NEW` for the handoff; on drop, write one FR-2 `outbox.dropped` event and send nothing; 1003 for an unknown id.
- **(d) Contact `PATCH` edits the nickname only.** `ContactsCore` has `set_nickname` but no number edit, so a body
  `number` is 422 `number`/`read_only`. Contacts carry no version, so `If-Match` is required (requirement 6) but its
  value is not compared.
- **(e) Contact response has no `at`.** U2.40's `Contact` has no timestamp; the body is
  `{id, party_id, number, nickname, source_msg_id}`. `ContactsCore::add` also refuses a blank `nickname` or
  `source_msg_id` (U2.40 rule), although `contacts.yaml` marks both nullable.
- **(f) Product list shape.** `outbound.yaml` types `value` as an array of strings; U2.41's `set_products` /
  `read_products` take `{name, unit, peti}` objects. The routes use the U2.41 objects, because a bare name has no
  unit and the route may not invent one. `outbound.yaml` (read-only here) needs to follow U2.41, or U2.41 changes.
- **(g) Send switch `If-Match`.** `SendSwitchCore::set` takes no expected version. The route compares `If-Match`
  with `SendSwitchCore::get` and answers 409 / 2001 on a mismatch; the core's own CAS still guards the write.
- **(h) Idempotency.** `Idempotency-Key` is required on every `POST` / `PATCH` but nothing claims it (no M03 `Idem`
  in these routers), so a replay is not answered from the stored first body.
- **(i) Spec vs contract.** Per the ruling and requirement 14: 2012 is HTTP 400 (spec AC 4 and AC 9 said 409); the
  send-switch body is `{party_id, send_on, version}` from `contacts.yaml` (AC 8 said `{on, version}`); contact
  `PATCH`/`DELETE` take `?contact_id=` (A8 said `number`); a duplicate number's problem field is
  `fields[0].path == "number"` (the `Problem` schema has `path`, not `field`).
- **(j) Not applied: actor rules, JID shape, length caps.** Out of scope by the ruling. The optional `...@g.us` shape
  check and the `approval_text` / `payable_wording` length caps were not applied: the LLD documents no caps.

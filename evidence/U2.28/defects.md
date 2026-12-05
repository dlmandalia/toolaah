# U2.28 defects and notes for the merger

Base: origin/main 7b595ae (includes CR-051, #552). Built under the feedback-1 ruling: this round is wire +
OpenAPI only (`wire/notes.rs`, `tests/wire_notes.rs`, `paths/notes.yaml`, `evidence/U2.28/**`); no `Cargo.toml`
and no `crates/toolaah-notes/**` edit. Each item below needs a file this unit does not own.

- **(a) Router mount.** app.rs must merge `wire::notes::router()` into the served router; owner merger/U2.01.
  `app.rs` serves `toolaah_api::router::router` only, and `StateBuilder` has no router hook. The router is
  `Router<AppState>`, so the mount is `.merge(wire::notes::router(auth))` before `.with_state(state)`, inside the
  `toolaah_api::edge::wrap` stack, where `auth` is the app's bridge `BridgeAuth` (the same one `wire::contacts`
  and `wire::outbound` get).
- **(b) D1': `postgres` feature not enabled in core-bin (CR-051 D1 is half done).** `crates/toolaah-core-bin/Cargo.toml`
  has `toolaah-notes = { workspace = true }` with no `features = ["postgres"]`. `toolaah_notes::store` is
  `#![cfg(feature = "postgres")]`, so core-bin cannot name `PgNoteStore`, `PgSettleStore` or `TradeCutter`
  (`cargo tree -e features -p toolaah-core-bin -i toolaah-notes` shows only `default`). Owner: a one-line
  merger CR (`toolaah-notes = { workspace = true, features = ["postgres"] }`). Accepted as a follow-on defect by
  the 2026-12-05 17:39 IST ruling (option a).
- **(c) D2': no production `Cutter` (CR-051 D2 is half done).** `TradeCutter<C: CutStore>` needs an M09 `CutStore`, and
  no Postgres `CutStore` exists (evidence/CR-051/defects.md item c). `Settle::new` also needs the ledger event hash
  rule `H` and a `SettleConfig` (Bullion and Delivery `chat_jid`), and `Deps` carries `Arc<dyn Db>`, not the
  `PgPool` the stores take. So `wire()` cannot build a real `SettleService`; with (b) fixed it could build
  `Notes<PgNoteStore>` only if a pool is reachable from `Deps`. Owner: M09 (Postgres `CutStore`), U2.00
  (pool in `Deps`, ledger event-hash rule, `SettleConfig` jids) and the wave integrator. Accepted as a follow-on
  defect by the 2026-12-05 17:39 IST ruling (option a).
- **(d) `wire()` sets no slot.** Because of (b) and (c), `wire()` leaves `NoteService` and `SettleService` unset
  (spec requirement 3: unset in test mode, exit 4 in prod). The routes answer 503 / 3004 `BUSY` while a slot is
  unset.
- **(e) AT-FR-126-a and AT-FR-127-a deferred.** Per the 2026-12-05 17:39 IST ruling (option a) they are deferred
  until the D1' CR lands (and D2' for the cutter); they do not fail this unit. They need the real M38 impls on the test DB through core-bin
  (spec requirement 13). Without (b) and (c) a core-bin test cannot build `Settle` over Postgres stores and a real
  cutter, and a fake store would not test what the AT defines. They are left out rather than skipped or faked.
- **(f) Cancel reason.** `NoteService::cancel` takes no `reason`; the route checks a body `reason` is a string and
  does not pass it on (paths/notes.yaml says so). Storing it needs a ports change (U2.37 / ports CR).
- **(g) Not done at this edge.** `Idempotent-Replay` and the `save` / `read` deadline classes come from the
  idempotency and edge layers once the router is mounted (a); the handlers do not repeat them.
- **(h) Bridge bearer on older routes.** The round-3 security review found that `toolaah-api` `routes/trades.rs`,
  `alloc.rs` and others accept `X-Source: wa` without checking the bridge bearer. This gap is pre-existing and
  outside this unit; the notes write routes now check it (`contacts::authorize`). Owner: a toolaah-api CR.

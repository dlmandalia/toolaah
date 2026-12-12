# CR-119 defects and open items

Built to `spec.md` of job 358 (issue #776), mount only, as ruled by Lakshmana 12-12 07:25 IST
(ADR-045 follow-up). Each item says whether it is closed here or stays open after this PR.

- **(a) D-602 closed for the mount.** `app::router` (the router `app::start` serves) now mounts
  `wire::notes::router` at `wire::notes::PATHS`: `POST /v1/trades/{id}/qty-cut`, `GET /v1/settlements`,
  `GET /v1/settlements/{id}`, `GET /v1/notes`, `GET` / `PATCH /v1/notes/{id}` and
  `POST /v1/notes/{id}/cancel`, over the core `AppState` inside their own `edge::wrap`.
  `tests/wire_notes_mount.rs` drives `app::router` with `MockNoteService` / `MockSettleService` in the
  slots: 202 `{ask}` for the UI qty-cut and 200 arrays for both lists.
- **(b) D-602c: the notes writes are mounted with a deny-all bridge auth (open).** No config-backed
  `BridgeAuth` exists in the workspace (only test impls), and `app.rs` `api_state` leaves
  `bridge_auth` unset. The notes mount uses `api.bridge_auth` when set and otherwise `NoBridge` in
  `app.rs`, whose `verify` is always false. So in the booted app any request with a bearer, and any
  `X-Source: wa` write, answers 401 / 1005 on the three writes before the port is called
  (`wire_notes_mount_any_bearer_is_401_deny_all`) until the real bridge auth is wired. A UI write
  with no `Authorization` header passes, as it does on the unmounted router. No secret or config
  handling is added here.
- **(c) The M38 slots stay unset in prod until CR-122 (#779) (open).** `wire::notes::wire` still sets
  no slot: core-bin names `toolaah-notes` without its `postgres` feature, there is no Postgres
  `CutStore`, and `Settle::new` needs the hash rule, `SettleConfig` and the settle jids. So the
  mounted routes answer 503 / 3004 in the booted app (`wire_notes_mount_unset_slots_are_503_3004`).
  CR-122 sets the real slots.
- **(d) Mounted `{id}` routes see two path params (fixed here).** As in evidence/CR-116/defects.md
  (g), `route_service` at the full path makes axum record the outer route's `{id}` and the inner
  router's `{id}`, so the old `Path<String>` extractor failed (500) once mounted. The five `{id}`
  handlers in `wire/notes.rs` now take the last `id` param (`id_param`); the unmounted router sees one
  param and behaves as before (`tests/wire_notes.rs` unchanged and green).
  `wire_notes_mount_qty_cut_ui_write_is_202` and `wire_notes_mount_id_routes_reach_the_port` check
  the id reaches the port.
- **(e) Rows to close, outside this job's owned paths (merger).** The D-602 row in
  evidence/U3.22/defects.md (mount half; the slot half moves to CR-122) and the (a) "Router mount"
  entry in evidence/U2.28/defects.md. The merger closes them.
- **(f) Not the whole U3.22 unblock.** Per the 12-12 ruling the live U3.22 run needs #775, this PR,
  #777, #778 and #779 together.

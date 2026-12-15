# CR-154 defects found while wiring the bridge runtime

All three are in files CR-154 does not own, so they are recorded here and not fixed.

## Defect 1: `.ts` import specifiers in the compiled `live` and `outbox_send` units

- **Where.**
  - `toolaah-wa-bridge/src/live/index.ts:40`, `:51` and `:55` (value imports of
    `../core_client/index.ts`, `../outbox_send/index.ts` and `./holding_store.ts`, each with
    `@ts-expect-error TS5097`).
  - `toolaah-wa-bridge/src/outbox_send/index.ts:11` (`./query_escalate_send_hook.ts`).
  - `toolaah-wa-bridge/src/outbox_send/query_escalate_send_hook.ts:86` (dynamic import default
    `'../send_log/index.ts'`).
- **What.** `tsc` emits specifiers unchanged, so `dist/live/index.js` imports
  `../core_client/index.ts`, which does not exist in `dist/`. Loading it fails with
  `ERR_MODULE_NOT_FOUND .../core_client/index.ts`. `node --test` on the sources works because Node
  strips types and the `.ts` files exist. `webhook_queue` loads from `dist/` because its `.ts`
  imports are type-only. The send-log dynamic import fails silently (`loadSendLog` returns
  `undefined`).
- **Reproduced.** With the `registerTsSpecifierHook()` call removed from `src/main.ts`, test 7f
  (`toolaah-wa-bridge/tests/serve/main_live.test.ts`) fails with `ERR_MODULE_NOT_FOUND ...
  core_client/index.ts imported from .../serve/index.js`.
- **Workaround here.** `toolaah-wa-bridge/src/serve/ts_specifier_hook.ts` rewrites relative `.ts`
  specifiers to `.js` for `.js` importers. `src/main.ts` registers it before it loads
  `./serve/index.js`.
- **Suggested fix and owner.** M31 bridge owner (the U2.12 / U1.85 units). Either set
  `rewriteRelativeImportExtensions` (TS 5.7+) with `allowImportingTsExtensions` in
  `toolaah-wa-bridge/tsconfig.json`, or switch the unit imports to `.js` specifiers. Then delete
  the hook. The prod image (#798) needs this too.

## Defect 2: the GOWA payload shape the stub and e2e send is not the shape `mapGowaPayload` accepts

- **Where.**
  - Mapper: `toolaah-wa-bridge/src/webhook_queue/index.ts:68` (`mapGowaPayload`) wants
    `{chat_id, sender_id, timestamp (RFC 3339), message: {id, text?, replied_id?, is_edited?}}`
    (fixture `toolaah-wa-bridge/test/webhook_queue/fixtures/gowa_text_message.json`).
  - Stub fixture: `toolaah-gowa-stub/fixtures/inbound_text.json:1-13` sends
    `{event, device_id, payload: {id, chat_id, from, from_name, timestamp, is_from_me, body}}`.
  - e2e client: `tests/e2e/notes/api.rs:650-651` (`inbound`) sends
    `{event, payload: {id, chat_id, from, from_name, is_from_me, body, replied_to_id?}}`, with no
    timestamp at all.
- **What.** Neither has a top-level `message` (nor a top-level `timestamp`), so the bridge answers
  `400 {"error":"invalid_payload"}`. The stub then returns `bridge_status` 400 and the e2e `inbound`
  fails. So AT-FR-128-a still fails after CR-154. The mapper-shaped payload reaches 200 (criterion
  6 in stack.log).
- **Suggested fix and owner.** Needs one decision on the real GOWA webhook shape (no contract in the
  repo; evidence/U1.83/gowa-payload.md is an assumption). Then either `mapGowaPayload` (M31 bridge
  owner) or the stub fixture and `tests/e2e/notes/api.rs` (test-harness owner, protected path) move
  to it. A contract schema under `contracts/` would stop it drifting again.

## 200 vs 202 on `POST /webhook`

- **Where.** `toolaah-wa-bridge/src/webhook_queue/index.ts:316`
  (`return { status: 200, body: { msg_id, state: "QUEUED" } }`). Issue #850 asked for 202.
- **What.** The handler answers 200, and CR-154 does not change it (intake: do not edit
  `webhook_queue`). The tests check 200. The stub and the e2e accept any 2xx, so nothing breaks.
- **Suggested owner.** M31 bridge owner and the issue author: either change the handler to 202
  (and its tests under `toolaah-wa-bridge/test/webhook_queue/`) or record 200 as the answer.

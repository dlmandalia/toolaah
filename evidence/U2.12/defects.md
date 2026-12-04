# U2.12 defects for the merger

Found while wiring `toolaah-wa-bridge/src/live/` (U2.12, M31). Each needs a change outside
U2.12's owned paths, so U2.12 did not make it.

## D1 site.toml has no core URL or bridge token key (CR to M00)
- `contracts/schemas/site.schema.json` defines no key for the core base URL or the bridge bearer
  secret file, and it rejects unknown keys at every level. `tailnet.host` is the node's own name.
- U2.12 keeps the typed `LiveConfig {coreBaseUrl, tokenFile}` and reads no site.toml key, so it
  invents none.
- Proposal: `core.url` (string, no credentials) and `core.token_file` (path, e.g.
  `/run/secrets/core_bridge_token`, the name in `03-hld-deploy.md` §1 and `deploy/compose.yaml`).
  Note `04-lld/02-w2-wiring.md` §4 says `/run/secrets/core_token`; the compose file says
  `core_bridge_token`.
- Effect: the bridge cannot start live from site.toml until this lands; the smoke is blocked.

## D2 The webhook queue has no holding record (U1.83)
- `timer_clock` (U1.86) needs a `HoldingStore` whose `markHoldingDue` survives a restart. The
  queue log only has `Q`, `T1` and `S` records and no hook to add one.
- U2.12 keeps the marks in its own fsynced `<queue dir>/holding.log` (`src/live/holding_store.ts`).
  If the queue gains a holding record, the live module can switch to it.

## D3 The bridge entry point does not start the live module (U0.9)
- `toolaah-wa-bridge/src/index.ts` is still the W0 skeleton (`export {}`): it opens no queue,
  serves no webhook and does not import `src/live/index.ts`.
- Needed: open the queue, read site.toml (after D1), build a GOWA HTTP sender, call
  `startLive(config, deps)`, and pass `handle.handoff` to `createWebhookHandler`. Also
  `SystemClock` (clock.ts) and the queue's `{nowMs}` clock must be adapted for the queue.

## D4 No bridge image or `primary`-profile bridge service (U2.14)
- `deploy/compose.yaml` pins `toolaah-wa-bridge@sha256:0000…` (placeholder) under profile `wa`
  only. The issue command `--profile primary up -d --wait` starts no bridge and no GOWA stub, so
  the smoke has no stack. The stub is in neither `deploy/compose.yaml` nor `compose.test.yml`.

## D5 GOWA stub fixture and queue mapping disagree (U1.109 vs U1.83)
- `toolaah-gowa-stub/fixtures/inbound_text.json` sends `{event, payload: {id, chat_id, from, body}}`.
  `webhook_queue.mapGowaPayload` expects `{chat_id, sender_id, timestamp, message: {id, text}}`.
  The stub fixture would get a 400 from the bridge. The smoke scripts post the queue's shape via
  the stub's `payload` option. One of the two must match real GOWA.

## D6 outbox_send acks only items it can stamp, after the GOWA send (U1.85)
- `handleGeneric` sends through GOWA first, then fails with `stamps` when the item has neither
  `claim_key` nor `reply_to` (or the lookup returns null). Such an item is sent but never acked,
  so core resends it and the chat gets it twice.
- U2.12's stamps lookup never returns null (unknown msg_id -> now, metrics only), but a
  `reply_to: null` item still hits the check before the lookup.
- The ack `Idempotency-Key` is `String(id)`; spec Assumption 6 said `ack-<id>`. U2.12 uses the W1
  value.

## D7 outbox_send reads `Date.now()` (U1.85)
- `src/outbox_send/index.ts` (`receivedAt`) and `booking_send_hook.ts` read `Date.now()`, which the
  clock rule (03-hld-test.md §4) allows only in `src/clock.ts`. Lint is still `tsc --noEmit`, so
  nothing enforces the ban yet (no ESLint config, U0.9).

## D8 No per-item send result from outbox_send (U1.85)
- There is no hook for "item sent / acked", so the live module cannot mark an entry SENT or DONE
  when its reply is acked. CLAIMED entries become DONE when a resend after a restart gets 200.

## D9 Possible double holding in a long outage (spec Assumption 3; M24 / U2.08)
- If core comes back after t1 + 45 s, the bridge has already sent its holding. Core's holding row
  (`due_at = now() + (45 s - elapsed)`) is already due and may send a second one, with a Q-ref.
  Core-side; not seen against a real core because no stack exists (D4).

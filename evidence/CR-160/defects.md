# CR-160 defects (live U3.22 run and payload review)

The bridge hop is fixed: in `live.log` every `Stub::inbound` answers 2xx (no
`bridge answered the inbound webhook with Some(400)` line), the bridge queues the real-shape
message with `ts` = the fake-clock receipt time, and core answers 202 (`CLAIMED`). AT-FR-128-a and
AT-FR-128-b still fail at a hop **after** the bridge. Nothing below is in a CR-160 owned path, so
each is recorded here and not fixed.

| ID | ATs affected | Steps | Expected | Actual | Owner |
|---|---|---|---|---|---|
| CR-160-1 | AT-FR-128-a/b (and AT-FR-126-a/b/c/d, same error) | `bash evidence/CR-160/run.sh` (scratch project `toolaah-cr160`, under the live-u322 lock); `Stub::inbound` of `T-0014 cut 35 kg, squared off mcx 152439` in LKS Bullion | Core turns the claimed inbound into the `settle_prem` ask and the bot posts it in the group (stub `GET /test/sends` has it) | Hop **core inbound -> ask -> outbox -> stub** fails. The bridge has `Q`, `T1`, `S CLAIMED` for the message (core 202), but no ask is ever sent: `GET /test/sends` is `[]` and the test fails with `settle_prem ask None posted in 120363000000000101@g.us: not seen after 60 polls`. Core logs at boot: `Asks unset: no valid default_issuer setting` and `WARN port Asks not wired in the test stack; placeholder answers 503` (`crates/toolaah-core-bin/src/wire/asks.rs:38`); `ingest: M28 serve_stdio() framing is not on this base; no warm child (A29)` (`crates/toolaah-core-bin/src/workers/ingest.rs:364-370`, the ingest worker idles, so no claimed message is parsed). The AI adapter logs `openai:gpt-6-luna warm-up: Error after 474 ms: cli not signed in` | core-bin integrator (Asks wiring, ingest worker), M29 (adapter sign-in in the test stack) |
| CR-160-2 | none today | Read GOWA `docs/webhook-payload.md` ("Available Webhook Events", "Receipt Events", "Reaction Message") | The bridge acts only on `event: "message"` | Out of scope for CR-160 (spec req. 6), so not filtered. Every GOWA event has the same `{event, payload}` envelope. `message.reaction`, `message.revoked`, `message.edited` and similar carry `payload.id`, `chat_id` and `from`, so they are queued and handed to core as plain inbound messages (with no text). `message.ack` has `payload.ids` (no `id`) and `chat_presence`, `group.*`, `device.*` have no `payload.id`, so they answer 400 `invalid_payload` field `payload.id`. Configure GOWA with `WHATSAPP_WEBHOOK_EVENTS=message`, or filter on `event` in the bridge | M31 bridge owner |
| CR-160-3 | none today | GOWA with `WHATSAPP_WEBHOOK_INCLUDE_OUTGOING=true`, or a message sent from the business phone | Own messages (`is_from_me: true`) are not treated as customer inbound | Out of scope (spec req. 6). `is_from_me` is dropped, so the bot's own messages would be queued and handed to core. The GOWA doc warns that a bot answering every `message` event must skip `is_from_me: true` | M31 bridge owner |
| CR-160-4 | none today | A real-shape media message (image, document) | `media_ref` is set as for the legacy `message.media_ref` | Out of scope (spec req. 6). The real shape has no `media_ref`; media fields are dropped, and a media message with no `body` is queued with no `text` | M31 bridge owner |
| CR-160-5 | AT-FR-124-b, AT-FR-124-c | Same run | Pass | Not on the inbound path (no WA message is sent in these ATs); seen only because the suite runs all ten notes ATs. `allot on the delivery day -> 422 ... "excess qty_delta is zero"` and `explicit allot of a future sale -> 200 (want a refusal): {"lines":[]}`. Listed for completeness, not analysed | M11/M12 owner |

## Log lines (from `live.log`)

```text
test notes::sc17::at_fr_128_a ... Error: settle_prem ask None posted in 120363000000000101@g.us: not seen after 60 polls
test notes::sc17::at_fr_128_b ... Error: settle_prem ask None posted in 120363000000000101@g.us: not seen after 60 polls
toolaah-core-bin: Asks unset: no valid default_issuer setting
toolaah-core-bin: WARN port Asks not wired in the test stack; placeholder answers 503
toolaah-core-bin: ingest: M28 serve_stdio() framing is not on this base; no warm child (A29)
toolaah-ai-adapter: openai:gpt-6-luna warm-up: Error after 474 ms: cli not signed in
$ curl -s http://127.0.0.1:18083/test/sends
[]
{"k":"Q","msg_id":"U3228EDD82D6C4","t0":1795753800000,"msg":{"msg_id":"U3228EDD82D6C4","chat_jid":"120363000000000101@g.us","sender":"919800000101@s.whatsapp.net","ts":"2026-11-27T04:30:00.000Z","edited":false,"text":"T-0014 cut 35 kg, squared off mcx 152439"}}
{"k":"T1","msg_id":"U3228EDD82D6C4","t1":1795753800000}
{"k":"S","msg_id":"U3228EDD82D6C4","state":"CLAIMED"}
```

The stub needed no change, and no e2e test looks wrong for the bridge hop.

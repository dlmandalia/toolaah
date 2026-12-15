# U1.83 GOWA webhook payload

The webhook contract is the real GOWA shape (CR-160), as documented by GOWA itself:
[aldinokemal/go-whatsapp-web-multidevice](https://github.com/aldinokemal/go-whatsapp-web-multidevice),
`docs/webhook-payload.md` ("Payload Structure", "Text Message", "Reply Message"; read at commit
`e8d9646efc1a442a3c5b551066bef8a1f1e697c3`). It lives in one function, `mapGowaPayload` in
`toolaah-wa-bridge/src/webhook_queue/index.ts`. Fixtures, copied verbatim from that doc:
`toolaah-wa-bridge/test/webhook_queue/fixtures/gowa_real_text_message.json` and
`gowa_real_reply_message.json`. The stub (`toolaah-gowa-stub`, `POST /test/webhook`) and the e2e
client (`tests/e2e/notes/api.rs` `Stub::inbound`) send the same shape.

A body whose `payload` is an object is read as the real shape. Any other body is read as the
legacy assumed shape below, with its old rules. So when both `payload` and `message` are present,
the real shape wins.

```json
{
  "event": "message",
  "device_id": "my-device",
  "device_jid": "628987654321@s.whatsapp.net",
  "payload": {
    "id": "3EB0C127D7BACC83D6A2",
    "chat_id": "628987654321@s.whatsapp.net",
    "from": "628123456789@s.whatsapp.net",
    "sender_display_name": "Saved Contact",
    "from_name": "John Doe",
    "timestamp": "2023-10-15T10:35:00Z",
    "is_from_me": false,
    "body": "I'm doing great, thanks!",
    "replied_to_id": "3EB0C127D7BACC83D6A1",
    "quoted_body": "Hello, how are you?",
    "replied_to_sender": "628987654321@s.whatsapp.net"
  }
}
```

In a group, `payload.chat_id` is the group jid (`…@g.us`) and `payload.from` is the participant
jid (`…@s.whatsapp.net`).

## Mapping to `wa_inbound` (contracts/schemas/wa_inbound.schema.json)

| GOWA field | Required | Type | `wa_inbound` target | Rule |
|---|---|---|---|---|
| `payload.id` | yes | non-empty string | `msg_id` | copied; missing/empty/wrong type -> 400 `invalid_payload`, field `payload.id` |
| `payload.chat_id` | yes | non-empty string | `chat_jid` | copied (the group jid in a group); field `payload.chat_id` |
| `payload.from` | yes | non-empty string | `sender` | copied (the participant jid in a group); field `payload.from` |
| `payload.timestamp` | no | RFC 3339 string | `ts` | first choice; when present it must match `YYYY-MM-DDTHH:MM:SS[.f](Z|±HH:MM)`, field `payload.timestamp` |
| `timestamp` (top level) | no | RFC 3339 string | `ts` | used only when `payload.timestamp` is absent; same check, field `timestamp` |
| `payload.body` | no | string | `text` | copied as data, never interpreted; omitted when absent; non-string -> field `payload.body` |
| `payload.replied_to_id` | no | string | `reply_to_msg_id` | copied when non-empty; `""` or absent means "not a reply"; non-string -> field `payload.replied_to_id` |
| (none) | | | `edited` | always `false` (edits are a separate GOWA event) |
| `event`, `device_id`, `device_jid`, `from_lid`, `from_name`, `sender_display_name`, `is_from_me`, `quoted_body`, `replied_to_sender`, media fields, any other key | no | any | (dropped) | ignored; the output never has keys outside the schema |

### `ts` fallback order

1. `payload.timestamp`, if present.
2. Else the top-level `timestamp`, if present.
3. Else the bridge's receipt time: the `t0` the webhook handler reads from its clock once at
   receipt (the `FakeClock` in the test image), as `new Date(t0).toISOString()`. No extra clock
   reading is taken.

A timestamp that is present but is not an RFC 3339 string is a 400; it never falls through.
Real GOWA always sends `payload.timestamp` on `message` events; the e2e `Stub::inbound` body has
none, so it gets the receipt time.

`event` and `is_from_me` are not acted on (no event-type or own-message filter) and media is not
mapped; see evidence/CR-160/defects.md.

## Legacy (assumed, U1.83)

Still accepted unchanged, so `test/webhook_queue/fixtures/gowa_text_message.json`,
`tests/serve/helpers.ts`, `src/live/live.test.ts` and `ops/smoke/wa-live.*` keep working. This
shape was made up for U1.83 (no GOWA contract was in the repo then); removing it is a separate job.

```json
{
  "event": "message",
  "chat_id": "120363000000000000@g.us",
  "sender_id": "919800000001@s.whatsapp.net",
  "pushname": "Made-up Sender",
  "timestamp": "2026-11-27T10:15:00Z",
  "message": {
    "id": "3EB0A1B2C3D4",
    "text": "JJPL 1 PETI 150169",
    "replied_id": "",
    "is_edited": false
  }
}
```

| Assumed GOWA field | Required | Type | `wa_inbound` target | Rule |
|---|---|---|---|---|
| `message.id` | yes | non-empty string | `msg_id` | copied; missing/empty/wrong type -> 400 `invalid_payload` |
| `chat_id` | yes | non-empty string | `chat_jid` | copied |
| `sender_id` | yes | non-empty string | `sender` | copied |
| `timestamp` | yes | RFC 3339 string | `ts` | copied; must match `YYYY-MM-DDTHH:MM:SS[.f](Z|±HH:MM)` (no receipt-time fallback) |
| `message.text` | no | string | `text` | copied as data, never interpreted; omitted when absent |
| `message.media_ref` | no | string | `media_ref` | copied; omitted when absent (no media download, out of scope) |
| `message.replied_id` | no | string | `reply_to_msg_id` | copied when non-empty; `""` means "not a reply" and is omitted |
| `message.is_edited` | no | boolean | `edited` | copied; absent means `false` |
| `event`, `pushname`, any other key | no | any | (dropped) | ignored; the output never has keys outside the schema |

A body with no `message` object (including one whose `payload` is not an object) fails with
field `message`, as before.

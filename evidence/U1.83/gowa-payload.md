# U1.83 assumed GOWA webhook payload

The repo has no GOWA webhook contract. This shape is **assumed** (made up for U1.83,
per intake) and lives in one function, `mapGowaPayload` in
`toolaah-wa-bridge/src/webhook_queue/index.ts`. Fixture:
`toolaah-wa-bridge/test/webhook_queue/fixtures/gowa_text_message.json`.
U1.109 / U2.12 match or correct it against a real GOWA capture.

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

## Mapping to `wa_inbound` (contracts/schemas/wa_inbound.schema.json)

| Assumed GOWA field | Required | Type | `wa_inbound` target | Rule |
|---|---|---|---|---|
| `message.id` | yes | non-empty string | `msg_id` | copied; missing/empty/wrong type -> 400 `invalid_payload` |
| `chat_id` | yes | non-empty string | `chat_jid` | copied |
| `sender_id` | yes | non-empty string | `sender` | copied |
| `timestamp` | yes | RFC 3339 string | `ts` | copied; must match `YYYY-MM-DDTHH:MM:SS[.f](Z|±HH:MM)` |
| `message.text` | no | string | `text` | copied as data, never interpreted; omitted when absent |
| `message.media_ref` | no | string | `media_ref` | copied; omitted when absent (no media download, out of scope) |
| `message.replied_id` | no | string | `reply_to_msg_id` | copied when non-empty; `""` means "not a reply" and is omitted |
| `message.is_edited` | no | boolean | `edited` | copied; absent means `false` |
| `event`, `pushname`, any other key | no | any | (dropped) | ignored; the output never has keys outside the schema |

All fields above are assumptions: names, nesting, the empty-string convention for
`replied_id` and the `is_edited` flag are not confirmed against GOWA.

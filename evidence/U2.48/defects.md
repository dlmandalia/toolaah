# U2.48 defects for the merger

Gaps found while building `wire/booking_post.rs`, `held_posts` and `post_banner`. None of the fixes is
in a path U2.48 owns, so none is made here.

## D1: no streaming body type in core-bin (SSE `events` route left out)
`GET /v1/booking-posts/{id}/events` is not mounted and `events_relay_sse` is not written. The U2.02 hub
(`workers::sse_hub::Hub::subscribe`) can be driven, but relaying its `Subscription` as a
`text/event-stream` body needs a type that implements `http_body::Body` (needs `http_body::Frame`) or
`futures_core::Stream` (for `Body::from_stream` / `axum::response::sse::Sse`). axum re-exports neither
`Frame` nor `Stream`, and `crates/toolaah-core-bin/Cargo.toml` (not owned) has no `http-body`,
`hyper`, `futures-core` or `tokio-stream`. Fix: add one of them to core-bin (CR), then add the route:
subscribe on the shared `Arc<Hub>` from `AppState` (cap 32, subscriber 33 is 503 / 3004), send
`retry: 2000`, a 15 s heartbeat, and relay `PENDING_POST` / `POSTED` / `HELD_UNPOSTED` /
`SEND_UNKNOWN` for the topic of that id. Also needed: the topic name and event data each publisher
uses (`{id, state, version, at}`, paths/booking_post.yaml) and a publisher in U2.47's txns; neither
exists yet.

## D2: U2.47 exports no held-list, alert-count or digest read
`toolaah_outbox::booking_post` has the clerk txns (`txn/clerk.rs`) but no read of the held rows
(with `age_s`, `last_reason`, `actions[]`), no live alert counts (`held`, `send_unknown`,
`unhanded_60s`, `oldest_age_s`) and no daily held digest (W14). So:
- `GET /v1/booking-posts/digest` is left out (spec Requirement 3).
- The `Clerk` adapter's `held` and `alerts` answer 500 / 9001 until U2.47 (or a follow-up unit)
  exports those reads. The routes and their shapes are tested through the `BookingPostApi` fake.
- `actions[]` must come from U2.47 (FR-149 rule: `mark_sent` in SEND_UNKNOWN, ACKED,
  HELD_UNPOSTED; `resend`/`drop` in SEND_UNKNOWN, HELD_UNPOSTED); the wire passes it through.

## D3: the held row has no `version`
api §2 and paths/booking_post.yaml list the row as `{id, state, age_s, auto_attempts,
manual_resends, last_reason, actions[]}` (`additionalProperties: false`), but every clerk write needs
`expected_version`. U2.48 adds `version` to the wire row and to the UI row type so the screen can
send it. Fix: add `version` (integer, minimum 1) to the `listHeldBookingPosts` row schema (U2.46
yaml, merger).

## D4: 2014-2016 are not in contracts/errors.toml
`ErrorCode` and the generated `toolaah_api` error codes stop before 2013, so `Problem` would turn
2014 / 2015 / 2016 into 500 INTERNAL. The wire builds those three problem bodies itself (same RFC 9457
fields, numbers from `toolaah_outbox::booking_post::CODE_*`). Fix: add 2014-2018 to `errors.toml`
and regenerate (U2.46 defect, merger), then send them through `Problem`.

## D5: `Guard` and `NotPresend` mapping
The U2.48 spec maps `BookingPostError::Guard` and `NotPresend` to 409 / 2014. 04-lld/00-error-codes-2.md
and paths/booking_post.yaml give `Guard` 500 / 2017 and `NotPresend` 400 / 2018 (U2.47's
`code_num` agrees). U2.48 follows its spec. If the merger prefers the error-codes file, change the
two arms in `impl From<PostError> for Refusal`.

## D6: drop `reason` and mark-sent `note` are not recorded
`clerk::drop` and `clerk::mark_sent` take no reason or note, so the adapter accepts them and drops
them. Fix: a U2.47 follow-up to store them with the FR-2 event.

## D7: the router is not mounted, and `If-Match` is not read
`StateBuilder` has no booking-post or router slot and the app serves only
`toolaah_api::router::router`, so `wire()` sets nothing (as `wire/contacts.rs` and
`wire/outbound.rs`). The yaml lists both `If-Match` and body `expected_version`; the wire uses the
body field (spec A5) and does not demand `If-Match`.

## D8: UI types are local
`src/api/gen` has no booking-post operations, so `held_posts/port.ts` and `post_banner/port.ts`
declare types mirroring api §2. Switch to generated types after the yaml is referenced from
`core-v1.yaml` and `npm run gen:api` is rerun (M00). Neither screen is registered in `routes.tsx`, and
the `client.ts` / `sse.ts` slots are not filled.

## D9: Idempotency-Key is required but not passed on (NFR-17)
The three POSTs require `Idempotency-Key` (422 / 1001 without it), but `clerk::resend` and `clerk::drop`
take no key and the core-bin wire has no idempotency store in front of them. A repeat of a mark-sent
replays through `AckOutcome::Replay`; a repeated resend or drop after the first one committed gets
409 / 2001 (stale version) or 2014 instead of the first result. The version check still stops a second
resend. Fix: the edge idempotency layer (`toolaah-idem`) in front of the mounted router, or a key on
the U2.47 clerk txns.

## D10: no length cap on `reason` and `note`
Both are dropped today (D6). Add a bound when U2.47 starts storing them.

# LLD delta v0.42: booking_post APIs, error codes, FR map v0.4, 28-11-26 — G4 PASS (Indrajit R3)
Nila. Part of `08-delta-v042-*`. OpenAPI: `contracts/openapi/paths/booking_post.yaml` (CR-030 **approved**, gates.md 18:45 O5, U2.46). Events: `contracts/events/booking_post.yaml`. Handlers: `crates/toolaah-core-bin/src/wire/booking_post.rs` (U2.48). Writes: `Idempotency-Key` (NFR-17) + `If-Match`, deadline, FR-2 per transition. Handlers never take a `Transaction` (L13).

## 1 Bridge -> core (U2.49 calls, U2.47 logic)
|route|body|result|
|---|---|---|
|`POST /v1/wa/outbox/{id}/ack`|`{gowa_msg_id, sent_at, t0, t1, t7, lease_token?}`|200 `{booking_post_id, state, posted}`. Linked via `idem_key` (row exists, incl. UNKNOWN) -> txn §3; late ack after expiry posts once (R2-1). Token audit-only. Unlinked -> audit, 200 `{posted:false}`. Re-POST after POSTED/DROPPED -> **NFR-17** (L2), never 2017|
|`POST /v1/wa/outbox/{id}/fail`|`{reason, class, definitive:true, attempt_no}`|200. Class must be in **`gowa_presend_class`** (L5) and `definitive=true`, else **400 2018** and the bridge reports `/unknown`. GOWA 4xx alone is never fail. Stale attempt -> **2014 / NFR-17 200** (L7). Bridge retries `/fail` on 3001/3004/3006 until lease end, never treats those as success|
|`POST /v1/wa/outbox/{id}/unknown`|`{reason, phase:'ATTEMPTING', attempt_no}`|200; same expiry txn as the sweeper (txn §4). Stale attempt -> 2014 / NFR-17 200 (L7)|
Until G5 fills the table, only `local_log` is seeded: FR-145 auto-retry is **dormant** except that class (O4; G7-10 exit = G5 fill + Dipen confirm). Pull (`GET /v1/wa/outbox`) booking rows carry **`lease_remaining_ms`** from `clock_timestamp()` at response build (R2-4); the bridge start-guard uses it.

## 2 UI -> core (U2.48)
|route|body|result|
|---|---|---|
|`GET /v1/booking-posts/held?state=`|state in `HELD_UNPOSTED,SEND_UNKNOWN,ACKED`|rows `{id, state, age_s, auto_attempts, manual_resends, last_reason, actions[]}`, cap 500. `mark_sent` offered in SEND_UNKNOWN, ACKED, and HELD_UNPOSTED (PRD v0.47 FR-148; O2)|
|`POST /v1/booking-posts/{id}/resend`|`{expected_version}`|200 `{state:'SENDING'}`; FR-149; UI warns "may duplicate"|
|`POST /v1/booking-posts/{id}/mark-sent`|`{expected_version, seen_in_group:true, note?}`|200 `{state:'POSTED'\|'ACKED', trade_id?}`. Human-ack (FR-148): session user, Clock time, audit. `seen_in_group` not true -> **400 2016**|
|`POST /v1/booking-posts/{id}/drop`|`{expected_version, reason}`|200 `{state:'DROPPED'}` (409 2014 from ACKED)|
|`GET /v1/booking-posts/{id}/events`|SSE|`PENDING_POST` / `POSTED` / `HELD_UNPOSTED` / `SEND_UNKNOWN` (32-stream cap)|
|`GET /v1/booking-posts/alerts`|-|`{held, send_unknown, unhanded_60s, oldest_age_s}`|
|`GET /v1/booking-posts/digest?date=`|-|daily held digest (W14)|
ACKED -> post: M20 ask-answer (kind `booking_post_f6`) reads the ask **unlocked** and calls `txn/ask_answer.rs` (L3).

## 3 Error codes (new in CR-030; text-only move, G4 PASS content otherwise unchanged)
Codes **2014-2018**: `00-error-codes-2.md` (single source of truth, per Lakshmana ruling, relayed, gates.md **09:05**). Table moved text-only from this section; `00-error-codes.md` unchanged for 1001-3006 / 9001.
Reused, always written together: `3001 QUORUM_LOST (HTTP 503)`, `3004 BUSY`, `3006 HELD`, 409 `VERSION_CONFLICT`. NFR-17 = 200 with the first result.

## 4 Rust/TS error model (`Result`)
Rust (U2.47): `pub enum BookingPostError { State{cur: BpState}, Version, SeenRequired, NotPresend, Guard(&'static str), Db(DbError /*3001/3004/3005/3006*/), F6Conflict{ask_id} }`; pub fns return `Result<Outcome, BookingPostError>`; `unwrap_used` deny. `F6Conflict` is Ok-side at HTTP (ACKED+ask, 200). TS (U2.49): `type Result<T,E> = {ok:true; value:T} | {ok:false; error:E}`; `SendLogError = 'FsyncFailed'|'Corrupt'|'Full'`; `FsyncFailed` on ATTEMPTING = no GOWA, `/fail {class:'local_log'}` (seeded, evidence_ref in 0204).

## 5 FR map (PRD v0.47)
|FR|LLD|unit / tests|
|---|---|---|
|FR-142|txn §2; api §1|U2.47; U3.27 S111 `ack_at < posted_at`|
|FR-143 ack = device **or** clerk-confirmed|data §1 CHECKs; T4; txn §3+§5|U2.47, U2.48; U3.27 no-ack=0 entry, clerk ack=1; U3.28 R6, R15|
|FR-144|txn §4 hold|U2.47, U2.48; U3.27 3-fail; confirm->HELD <= 10 s (L10)|
|FR-145|txn §4 retry; api §1 `/fail` + `gowa_presend_class`|U2.47; U3.27 fail,fail,ack; U3.28 R1, R9, R22|
|FR-146|txn §3 CAS, T2 UNKNOWN->DONE (R2-1)|U2.47; U3.27/U3.28 lease expiry then ack = 1 entry; resend/mark-sent repeat = 1|
|FR-147|txn §4 expiry; api §1 `/unknown`|U2.47, U2.49; U3.27 0 auto-resend; U3.28 R3, R18|
|FR-148 mark-sent in SEND_UNKNOWN, HELD_UNPOSTED, ACKED; audit|api §2; txn §5 (O2, v0.47)|U2.48+U2.47; U3.27 audit user+time, still 1; U3.28 R15|
|FR-149 not seen = resend only|api §2 2016 + `actions[]`; txn §5|U2.48; U3.27 not-seen: no mark-sent, resend only|

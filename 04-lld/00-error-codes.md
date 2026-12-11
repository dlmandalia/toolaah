# LLD W0: error codes and error model (M00) v0.2, 27-11-26
Nila, G4 pre-start. Sources: `03-hld-modules.md` §1 (`contracts/errors.toml`), ADR-003, ADR-017, PRD v0.20, review `_reviews/indrajit-g3-hld.md` (R1 = blocker/major list). Stack per ADR-013: Rust, so the model is `Result<T, E>` (the brief's `expected<T,E>` is the C++ form; C++23 was rejected by ADR-013, not overridden here).

## 1 Model
- Pure crates (M07, M08, M11, M23, M28, M15): `Result<T, ModErr>`, `ModErr` = `#[derive(Copy, Clone)] enum` with no heap fields (no `String`); detail is a `&'static str` + small ints. No panics: `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]`.
- Service crates: `Result<T, toolaah_types::Error>`; `Error { code: ErrorCode, detail: Cow<'static, str>, fields: SmallVec<[FieldErr; 4]>, ask_id: Option<AskId> }`. Each `ModErr` has `impl From<ModErr> for Error` (one mapping table per crate, unit-tested).
- `ErrorCode` = `#[repr(u16)] #[non_exhaustive] enum`, generated from `contracts/errors.toml`; numbers never reused or renumbered (additive only, ADR-012 CR rule).
- HTTP body = RFC 9457 problem+json: `{type: "urn:toolaah:err:<CODE>", title, status, code, code_num, detail, fields[{path, rule}], ask_id?, retry_after_ms?, trace_id}`. TS and wa-bridge types generated from OpenAPI.
- DB errors map in M01 only: 40001/40P01 -> one retry (ADR-017), then `RETRY_EXHAUSTED`; 23505 on named indexes -> domain code (table below); sync-standby wait over deadline -> `QUORUM_LOST`.
- Statuses that are not errors (no problem body): `IN_PROGRESS` 202 and `REPLAY` 200 (NFR-17).

## 2 Codes (stable)
|num|code|HTTP|when|source|
|---|---|---|---|---|
|1001|VALIDATION|422|schema/business rule fails; `fields[]` lists each|errors.toml; FR-113|
|1002|AMBIGUOUS|422|two readings (MCX vs net, side, party); ask opened, `ask_id` set, 0 writes|errors.toml; FR-5, FR-108|
|1003|NOT_FOUND|404|id unknown|LLD add|
|1004|PAYLOAD_TOO_LARGE|413|body/file > 10 MB|LLD add; ADR-013 (10 MB cap)|
|1005|UNAUTHORIZED|401|bridge bearer token wrong|LLD add; HLD §1 headers|
|1006|PRECONDITION_REQUIRED|428|edit without `If-Match`|LLD add; FR-10|
|2001|VERSION_STALE|409|stale `If-Match`/expected_version, 0 writes|errors.toml; FR-10|
|2002|DUPLICATE_HELD|409|23505 on `trade_dup_key_uq` (NFR-25); ask opened, 0 writes|errors.toml; R1 blocker 3|
|2003|BAR_ALLOCATED|409|23505 on `allocation_bar_live_uq`|LLD add; NFR-24|
|2004|WEIGHT_TOLERANCE|422|bar outside commodity tolerance|LLD add; FR-15|
|2005|RELEASED_LOCKED|409|qty below delivered, or party change with RELEASED rows|LLD add; ADR-005 §2|
|2006|BLOCKED_DO|422|DO check or pack part missing|errors.toml; FR-89..91, FR-118|
|2007|SERIES_CONFLICT|409|number reuse attempt|LLD add; FR-47, FR-99|
|2008|CLAIM_LEASE_LOST|409|write txn finds other `attempt_id` on `msg_claim`; no write|LLD add; G4 F1|
|2011|GATE_STILL_CLOSED|409|UI release while FR-133 CLOSED or (for a party row) switch OFF|CR-047; 06-delta-v032-data §5|
|2012|APPROVAL_REQUIRED|400|FR-133 open without confirm + `approval_text`|CR-047; 06-delta-v032-data §5|
|3001|QUORUM_LOST|503|VPS or link out, or no sync standby ack within deadline; HTTP 503; no degrade to async; `retry_after_ms`|errors.toml; ADR-006; Lakshmana 07:51|
|3002|AI_EXHAUSTED|n/a|ai-adapter chain ended; core opens ask (never HTTP to users)|LLD add; FR-120|
|3003|DEADLINE|504|deadline passed before BEGIN; 0 writes (never after BEGIN)|LLD add; R1 blocker 1; G4 F2, F7|
|3004|BUSY|503|load-shed or permit full (core fails fast); `retry_after_ms`|LLD add; G4 F10, N1|
|3005|RETRY_EXHAUSTED|503|deadlock/serialization after 1 retry|LLD add; ADR-017|
|3006|HELD|503|COMMIT wait not confirmed (deadline or sync-rep warning); not acked; bridge HELD|LLD add; G4 F3|
|9001|INTERNAL|500|bug; logged with trace_id; 0 partial state (NFR-18)|LLD add|
ASSUME: the 15 "LLD add" codes join `errors.toml` in W0; Indrajit G4 review may rename. HLD named only 6.

## 3 Rules
- Every error path writes nothing (single txn rollback); asks are written in their own txn and carry the ask id back.
- WA path never shows a code: M24 maps code -> reply text template (`prompts/` not used; fixed strings in M22).
- 4xx are not retried by callers; 503 `QUORUM_LOST`/`BUSY` retried by wa-bridge with backoff (FR-76) using the same Idempotency-Key.
- Fuzz rule (07-test-plan §1): parsers return typed `Err`, never panic.

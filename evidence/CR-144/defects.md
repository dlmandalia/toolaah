# CR-144 defects: what the bridge seams leave open

Base: origin/main 3811850f. CR-144 adds `crates/toolaah-core-bin/src/bridge.rs`: `BridgeToken`
(the `BridgeAuth` over `/run/secrets/core_bridge_token`, read once, constant-time compare) and
`WaOutbox` (the `WaOutboxSource` long-poll and ack over the M21 queue, scoped to `wa_reply`,
`wa_react` and `wa_file`). `app::api_state` sets `bridge_auth` when that file loads and `wa_outbox`
with a `PgDb` handle. `WaFlow` is still unset, so a correct bearer on `/v1/wa/*` gets 503 `3004`
(`bridge_seams_router_token_file_bearer_then_3004`). `crates/toolaah-api/src/router.rs` and
`routes/wa.rs` are unchanged: `wa_routes` / `asks_routes` already pick 401, bearer-then-503 or live
from the slots. Every gap below is recorded, not built or worked around; no file outside the owned
paths is changed. Run output: `red.log`, `linux.log`, `windows.log` (all from `run.sh`).

| # | Gap | Evidence | Owner |
|---|---|---|---|
| a | **Two files still describe `wa_outbox` / `bridge_auth` as unwired.** `src/test_mode.rs` says `bridge_auth` stays unset and the `wa_outbox` seam always gets the placeholder; with CR-144 the test stack (which always has a `PgDb`) gets the real `WaOutbox`, and `bridge_auth` is set whenever the token file loads. `evidence/U2.00q/remaining.md` row 36 still lists both seams as "none". Neither file is owned here. | `crates/toolaah-core-bin/src/test_mode.rs:14-15` `//!   outside that list exits 4 with nothing filled. The api \`wa_outbox\` seam gets the same` / `//!   placeholder under the name \`wa_outbox\`; \`bridge_auth\` stays unset (fail closed).`; `evidence/U2.00q/remaining.md:36` `\| api seams \`wa_outbox\`, \`bridge_auth\` \| none \| owner: evidence/U2.08/defects.md D7; #515 \|`; `evidence/U2.00q/remaining.md:84` `` `/asks/{id}/answer` answer 401 (no `bridge_auth`) before any 503. `` | core-bin test stack owner; merger (remaining.md) |
| b | **The bridge source does not claim `holding` rows (departs from the intake scope and the 14-12 ruling, spec Assumption 1).** `workers/holding.rs` owns `holding` rows: it locks a row only while `NEW` and sends the holding reply only for an `IN_PROGRESS` claim, as a `wa_reply` row that this source then delivers. If the bridge also claimed `holding` rows they would go out without that check, possibly next to the final reply, which F19 forbids. `KINDS` is therefore `wa_reply`, `wa_react`, `wa_file`; `bridge_seams_pg_kinds_and_ack` shows a due `holding` row stays `NEW`. **Needs a human to confirm.** | `crates/toolaah-core-bin/src/workers/holding.rs:16-19` `//!   No outbox row lock is held while \`msg_claim\` is locked. Only when the claim is \`IN_PROGRESS\`` / `//!   is the reply enqueued (M21 \`Outbox::enqueue\`, kind \`wa_reply\`, the holding payload) and the row` / ... `//!   sent and the row is left for the save txn to mark DONE (F19).`; `crates/toolaah-core-bin/src/bridge.rs` `pub const KINDS: [&str; 3] = ["wa_reply", "wa_react", "wa_file"];`; `linux.log` `test bridge_seams_pg_kinds_and_ack ... ok` | Dipen / Lakshmana (ruling) |
| c | **The long-poll deadline is not set here; on this base it is already long enough.** The spec expected `GET /v1/wa/outbox` to be cut at the 3 s GET deadline until CR-140. CR-140 (#828) is on the base: the `poll` class is 30 s, and the route refuses `wait_ms` above 25 000, so a full long-poll finishes before the deadline. Nothing to change; recorded because the spec assumed otherwise. | `crates/toolaah-api/src/edge/deadline.rs:37-38` `/// Hard deadline for \`GET /v1/wa/outbox\`, class \`poll\` (04-lld/02-w2-wiring.md §1).` / `pub const POLL_DEADLINE: Duration = Duration::from_millis(30000);`; `crates/toolaah-api/src/routes/wa.rs:165-166` `if v > 25_000 {` / `return Err(invalid("wait_ms", "maximum"));`; `git log --oneline origin/main` `54eaf69a Merge pull request #828 from dlmandalia/factory/379-cr-140-d-620` | none (CR-140 done) |

## Notes

- The token path is the fixed constant `bridge::BRIDGE_TOKEN_PATH` (14-12 ruling 1): the file
  `deploy/compose.yaml:189-190` (`core_bridge_token:` / `file: ./site/pc/secrets/core_bridge_token`)
  and `deploy/site/common/secret-files.toml:46` (`mount_path = "/run/secrets/core_bridge_token"`)
  mount into core. No env var, site key or `StartConfig` field is added.
- CI and the test stack have no file at that path, so `bridge_auth` stays unset there and
  `tests/pg_boot.rs` still sees 401 on the bridge paths (`linux.log`: `test pg_boot ... ok`).
- A bad row (`chat_jid` missing or empty, payload not an object, kind outside `KINDS`) is
  `Queue::fail`ed and logged by id only: `linux.log` `toolaah-core-bin: wa outbox row 1: bad payload`.
- The tests write their token files under the temp dir and print no token value; the stderr lines
  in the logs name the path and the reason only.

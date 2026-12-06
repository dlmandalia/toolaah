# U2.62 defects and gaps

Each item below is either a known gap that the spec or the LLD scopes out of this unit, or a
defect found while building it. Each one names the check that covers it.

a. **23505 and P0001 are classified by message text.** The `Tx` port returns no SQLSTATE. A unique
   violation or a `RAISE ... 'toolaah:<rule>'` reaches the flow as `INTERNAL`, with the server
   message in `Error.detail` (`toolaah-db` `PgTx`: `db: {e}`). So `delivery_net::map_error` matches on
   `delivery_net_do_party_side_commodity_key`, `toolaah:net_immut`, `2028 TRADE_CLOSED_SHORT` and
   `toolaah:net_sums`. A typed SQLSTATE (or constraint name) on `toolaah_ports::Error` needs a
   ports CR. Covered by `errors::delivery_net_map_*` and `pg::txn::delivery_net_pg_23505_*`.
b. **`int` columns through `Tx::fetch_i64`.** `msg_claim.attempt_id` and `series.next_no` are
   `int`, and the adapter decodes only `bigint`. This unit casts both (`MSG_CLAIM_FENCE_SQL`,
   `ASK_SERIES_LOCK_SQL`). The real-database run found that U2.56's
   `carry_settle_ask::MSG_CLAIM_FENCE_SQL` (`SELECT attempt_id ...`, no cast) fails to decode
   through a sqlx `Tx`: "Rust type `i64` is not compatible with SQL type `INT4`". The U2.56 WA
   picks therefore cannot pass their fence on a real database. That file is outside this unit's
   paths, so it needs its own CR.
c. **Missing `ErrorCode` variants.** `toolaah_ports::ErrorCode` has no 2024, 2028, 2030 or 2033.
   `DeliveryNetError` carries them crate-locally, with `*_CODE` / `*_NAME` / `*_HTTP_STATUS`, as
   `ShortPickError` does. Adding them to `contracts/ports` and `errors.toml` is a ports CR.
d. **No production FR-55 seam.** `NetFr55` is a trait plus test fakes. The real implementation
   (the CR-064 invoice line, `excess_entry`, EXTRA_BILLED, called with `new_member = false` only) is
   the follow-up wiring CR's job. Until then nothing bills FR-55 extra through this flow.
e. **No net-ask outbox text.** The new `net_fix` / `carry_settle` net asks get no `wa_reply`
   outbox row here. The net-ask WA text is owned by U2.63 (`toolaah-notify/src/net_ask/**`).
f. **Not wired yet.** `DeliveryService::handover` still runs `handover::Handover` (lock, release,
   commit). `DeliveryNet` is not called by any route or WA path until the follow-up wiring CR that
   Lakshmana files when this unit merges. That CR also decides how `final_trades` is computed from
   the FR-56 inputs.
g. **Real-database URL role.** `toolaah_app` cannot apply the full migration set to a fresh
   schema: 0110 grants `pg_monitor`, and 0204 revokes TRIGGER on `outbox`/`trade` before 0205
   creates triggers there. So `TOOLAAH_TEST_DB_URL` for `--features postgres --test delivery_net`
   must name the owner role (the compose `postgres` superuser). The run logs show the URL with
   the user only; the password comes from `tests/.secrets` through `PGPASSWORD` and is never
   printed.
h. **FU from CARRIED keeps its ask OPEN.** Following the binding txn §3 steps 5 and 9, only
   FU-from-SP expires the `carry_settle` ask (intake said "fulfilled from CARRIED"). Covered by
   `credit::delivery_net_fu_from_carried_does_not_expire`. The approver should confirm with
   Lakshmana if this matters.

# LLD delta v0.61: data

## invoice_bar (CR-082, `contracts/sql/0221_invoice_do_link.sql`; ADR-024 amended 07-12 06:45)
```
invoice_bar(invoice_id bigint NOT NULL REFERENCES invoice(id), bar_no text NOT NULL, weight_e4 bigint NOT NULL,
  PRIMARY KEY (invoice_id, bar_no));
trg_inv_bar_ins BEFORE INSERT ON invoice_bar FOR EACH ROW -> inv_bar_ins():
  PERFORM 1 FROM invoice WHERE id = NEW.invoice_id AND issued_at IS NULL FOR SHARE;  -- none: P0001 toolaah:invoice_issued (2024)
  count(*) of the invoice's rows >= 128 -> P0001 toolaah:invoice_bar_cap (2020)
GRANT SELECT, INSERT ON invoice_bar TO toolaah_app; GRANT SELECT ON invoice_bar TO toolaah_ro;
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER, REFERENCES ON invoice_bar FROM toolaah_app, public;
```
- **Fill.** M14 ingest (`POST /v1/invoices`) copies the payload `bars: [{bar_no, weight}]` (the `doc_extract.bars` shape, weight a 1e-4 integer string) in one multi-row INSERT (`toolaah_docs::invoice::sql::INVOICE_BAR_INSERT`, weight cast to `bigint` in SQL), right after the RECEIVED `invoice` INSERT and before `ledger_head`, in the same txn. At most 128 rows per invoice (the guard). A duplicate `bar_no` is 23505 on the PK and maps to 2020 `INVOICE_CHECK`, HTTP 400; a missing `bar_no` or a non-integer weight fails the statement and the txn rolls back. No `bars` key or an empty list inserts nothing. Lock slot: `invoice` (F8).
- **Read.** `PgDoFactsLookup` (M16, `toolaah-do`) for the DO check facts: rule 7 maps each row to the one allotted bar with the same `bar.bar_no` and `bar.weight` (no single match fails rule 7; no rows fails it closed), and rule 8 takes `totals.qty` = sum of `weight_e4` and `totals.amount` = `payload.net_paise`.
- **Budget.** The bars INSERT is inside the M14 ingest p99 60 ms (including COMMIT); the pack line (M16) gains the `invoice` lock and the `do_id` stamp. The budget files themselves are updated outside CR-082 (`evidence/CR-082/defects.md` (c)).

## do_collector (CR-086, `contracts/sql/0222_do_collector.sql`; ADR-026)
```
do_collector(doc_id bigint PRIMARY KEY REFERENCES doc(id), collector_name text NOT NULL,
  aadhaar_last4 char(4) NOT NULL CHECK (aadhaar_last4 ~ '^[0-9]{4}$'), letter_ref text NOT NULL,
  created_at timestamptz NOT NULL DEFAULT now());
GRANT SELECT, INSERT ON do_collector TO toolaah_app; GRANT SELECT ON do_collector TO toolaah_ro;
REVOKE UPDATE, DELETE, TRUNCATE, TRIGGER, REFERENCES ON do_collector FROM toolaah_app, public;
```
- **Fill.** M16 pack (`POST /v1/dos`, `PgDoStore::insert_do`) inserts one row from the request's `authority_letter` (`NewDo.collector`): the letter's `collector_name`, the 4 digits and `letter_ref`, bound values in one static statement. It runs inside the DO txn as the last statement, after the invoice `do_id` stamp, so a blocked check (the route packs only after `checks` pass), a conflict or any error writes no row. It locks only its own new row and the `doc` row the txn created, so it adds no slot to `lock_order.txt` or `PACK_LOCK_SEQUENCE`. A request with no letter writes no row. `-Rk` reissue keeps the `doc` id and never touches the row. Only the last 4 Aadhaar digits are ever accepted or stored.
- **Read.** `PgDoStore::collector(id)` (M16, `toolaah-do`, no row locks) returns `DoCollector`, shown only as `<name> ****<last4>`. Rule 9 never reads this table: both the letter and the presented collector come from the request, so a past collector is never auto-filled. The FR-94 snapshot and `toolaah-render` do not carry the collector.

## idempotency_key (CR-108, contracts/sql/0223_idempotency_key.sql; ADR-028)
```
idempotency_key(key text NOT NULL, route text NOT NULL, request_hash bytea NULL,
  state text NOT NULL CHECK (state IN ('CLAIMED','DONE')), http_status smallint NULL, response bytea NULL,
  created_at timestamptz NOT NULL DEFAULT now(), done_at timestamptz NULL, PRIMARY KEY (key, route));
GRANT SELECT, INSERT, UPDATE ON idempotency_key TO toolaah_app;   -- no DELETE or TRUNCATE, no other role
```
- **Claim.** M03 `PgClaimStore` (`toolaah-idem`, feature `postgres`) runs `INSERT (key, route, request_hash, state) VALUES (.., 'CLAIMED') ON CONFLICT (key, route) DO NOTHING`, then reads the row, in its own short txn with `lock_timeout` 1 s, before the business txn. A new row is `IN_PROGRESS` at the caller's lease (t0 + 62.85 s).
- **Replay and conflict.** `DONE` answers the stored `http_status` and `response` (UTF-8; anything else is `INTERNAL`). A fresh `CLAIMED` row answers `IN_PROGRESS` and writes nothing. `IdemService::claim_request` stores the request hash on a new row; an existing row with another hash (a stored NULL included) is 1001 `VALIDATION` (422) with no write. The port's `claim` stores no hash and skips the check.
- **DONE in the business txn.** `Idem::finish` runs one static `UPDATE ... SET state = 'DONE', http_status, response = convert_to(.., 'UTF8'), done_at = now() WHERE key AND route AND state = 'CLAIMED'` through the caller's `Tx` and never commits it; a `None` status or body is NULL (a `Bool` presence flag, since `Param` has no null). Commit means DONE; rollback leaves the row `CLAIMED` with NULL status, response and `done_at`. No row matched is 2008 `CLAIM_LEASE_LOST`.
- **Derivations (no column beyond ADR-028).** Route is fixed per store instance; core-bin's store uses `REST_ROUTE` `/v1`, since the contract keys replay on the key alone. Staleness: a row is stale when `state = 'CLAIMED' AND created_at + 62.85 s < now()` (DB time); `created_at` is the start of the current lease, reset to `now()` by take-over (`cas_takeover`) and to `now() - 62.85 s` by shutdown `release_own`. Fence: `attempt_id` reads as 1 and is not compared; the `state = 'CLAIMED'` predicate on the DONE update, under the row lock in the business txn, lets only the first attempt to commit write DONE. No sweep: `expired` is empty and `fail` writes nothing, so the sweeper never renews or fails these rows; a stale row is taken over by UPDATE on the client's retry. Nothing deletes rows.
- **Locks.** The claim, take-over and release txns lock only their own rows; in the business txn the DONE update locks only its own row, last, so the table adds no slot to `lock_order.txt`.
- **Pool.** `PgClaimStore` runs on `PgDb::reads()` like the other core-bin Postgres services; its 1 s acquire timeout applies instead of `CLAIM_ACQUIRE_TIMEOUT` 250 ms (`PgDb` has no claim pool; evidence/CR-108/defects.md). `msg_claim` and `/wa/*` are unchanged.
- **REST claim outcome (CR-100).** `IdemService::claim_rest(key, &request_hash, t0)` returns `RestClaim`: `Run { attempt_id }` when this call inserted the row (the store reports it from `INSERT ... RETURNING`, never from comparing leases) or took over a stale `CLAIMED` row through the `cas_takeover` UPDATE; `Replay` with the stored `http_status` and `response` when the row is `DONE` with the same hash; `InProgress` when the row is `CLAIMED` in lease or the take-over matched nothing. A stored hash that differs (NULL included), or a key that is empty or over 128 bytes, is 1001 `VALIDATION` with no write and no take-over. The hash is `rest_request_hash(method, path, actor, body)`: SHA-256 over the method, the concrete request path without the query string, the `X-Actor` value and the raw body, each prefixed by its byte length as a big-endian u32; so a key reused on another route, resource id or actor is 422, never another request's body. The caller still writes DONE with `finish` in its business txn. No route calls `claim_rest` yet (evidence/CR-100/design.md).

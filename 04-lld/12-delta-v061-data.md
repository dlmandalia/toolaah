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

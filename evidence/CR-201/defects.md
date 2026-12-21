# CR-201 live run: open defect

The contacts router is mounted now. `POST /v1/parties/{id}/contacts` was 404 in CR-195 and is now
routed to the handler. 10 of the 12 `pending_delivery::` tests still fail, for a reason outside this
CR's owned paths.

| # | Defect | Evidence | Owner path |
|---|--------|----------|------------|
| a | `toolaah_app` has no INSERT on `party_contact`. The core connects as `toolaah_app`, so `POST /v1/parties/{id}/contacts` is 500 / 9001 `database error`. That is the first step of each of the 10 failing tests. `0014_grants_roles.sql` grants `select, insert, update on all tables in schema public` once and sets no default privileges. `0202_party_contact.sql` creates `party_contact` and `party_send_switch` later and grants nothing. `0219_toolaah_app_grants.sql` adds SELECT only. | `postgres-errors.log`: `ERROR: permission denied for table party_contact` on `INSERT INTO party_contact ...`. `e2e.log`: `core POST /v1/parties/N/contacts -> 500`. | `contracts/sql/` (a new additive grant migration), not owned by CR-201 |

The fix is a follow-up CR with an additive migration, in the same style as `0214`'s grants block:

- `party_contact`: `insert`, `update (nickname)` and `delete` for `toolaah_app`, because the store
  deletes contacts.
- `party_send_switch`: `insert` and `update`.
- `usage` on any identity sequence the inserts need.

The 2 passing tests are `r7_date_param_in_header_and_body_are_400_2026` and
`r7_date_params_in_query_are_400_2026`. They create no contact.

Run with no Postgres URL set: `quorum_lost` 0 and `unexpected_503_504` 0 (`summary.json`).

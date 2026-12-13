# CR-133 defects: what the Postgres `Read` port still does not serve

CR-133 adds `pg::PgReadStore`, `pg::PgStatusStore` and `status_sse::StatusProvider`, so
`ReadViews<PgReadStore, StatusProvider<PgStatusStore>>` serves `dashboard`, `pending` and `status`
from Postgres. This closes the `ReadStore` and `StatusStore` part of evidence/U2.09/defects.md
row 1. The rows below stay open.

| # | Item | What is missing | Why it is not built here | Owner |
|---|---|---|---|---|
| 1 | `Read::events` over the `event` table | No store reads `event` for `GET /events`. `StatusProvider::events` returns `INTERNAL` "events not served" without a DB read; it never returns an empty or made-up page. | (a) `contracts/openapi/paths/read.yaml` (`listEvents`, lines 135-180) gives the response item only as `items: type: object`, so there is no item shape (which columns, how `before`/`after` jsonb and `hash` bytea are written) to build and test against. (b) `event.object_id` is `text not null` (`contracts/sql/0010_event_ledger.sql`), while the port passes `object_id: Option<i64>` (`contracts/ports/src/service.rs`, `Read::events`; read.yaml `object_id` is `integer`/`int64`). Matching an `i64` against `text` ids needs a rule (cast which side, what to do with non-numeric ids) that is a contracts decision. Both are under `contracts/**`, which this CR may not edit. | A new CR: the event item schema in read.yaml and the `object_id` type rule, then an events store |

## Lines this is based on

```
$ sed -n 165,175p contracts/openapi/paths/read.yaml
              type: object
              required: [items, next_cursor]
              properties:
                items:
                  type: array
                  items:
                    type: object
                next_cursor:
                  type: string
                  nullable: true

$ grep -n "object_id: \|object_id text" contracts/sql/0010_event_ledger.sql contracts/ports/src/service.rs
contracts/sql/0010_event_ledger.sql:15:    object_id text not null,
contracts/ports/src/service.rs:485:        object_id: Option<i64>,
```

## Other gaps found while building

None blocking. `v_dashboard_party_period`, `v_pending` and `v_trade_position` have every column
the row types need, with the types they decode to (`bigint`, `text`, `int` for `version`); the
pg run in `linux.log` decodes all three.

A note for the core-bin wiring CR (not a defect of this CR): the new pg tests run as the migration
owner on a fresh schema, so they do not exercise the runtime role's grants. Those grants are in
the contract SQL:

```
$ grep -rn "grant select on v_" contracts/sql
contracts/sql/0219_toolaah_app_grants.sql:5:grant select on v_trade_position to toolaah_app;
contracts/sql/0100_read_views.sql:40:grant select on v_dashboard_party_period, v_pending to toolaah_app, toolaah_ro;
```

So `toolaah_app` can read all three views; `toolaah_ro` has no grant on `v_trade_position`
(sql/0014 grants "on all tables" once, before 0105, with no default privileges). Whichever role
core-bin gives the `Read` pool must be `toolaah_app`, or `v_trade_position` needs a grant in a
contracts CR.

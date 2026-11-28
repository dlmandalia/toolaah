# U1.61 contract gaps (for an M00 change request)

The M25 stock and allotment routes answer with what the `StockService` /
`AllocService` ports return (`contracts/ports/src/service.rs`). The gaps below
need a contracts change before a route can close them. U1.61 changed no port,
DTO or fixture.

## Fixture fields the ports cannot supply

| Operation | Fixture field | Why the route omits it |
|---|---|---|
| `createReceipt` | `bar_ids` | `StockService::receipt` returns only `ReceiptId`. |
| `markBarSameDistinct` | `decision` | `StockService::dup_bar` returns `()`, and the request has no same/distinct choice to echo. |
| `runAllotment` | `plan_id` | `AllocService::commit` returns `Plan { lines }` with no id. |
| `uploadManualAllotment` | `plan_id` | `AllocService::path_b` returns `Plan { lines }` with no id. |

The route responses are `{"receipt_id"}`, `{"bar_id"}` (from the path) and
`{"lines": [{"bar_id", "trade_id", "pinned"}]}`. The tests compare only these
keys against the golden fixtures.

## Routes left out

- `patchBar` (`PATCH /bars/{id}`): `StockService` has no edit method.
- `previewAllotmentImpact` (`GET /allotments/impact`): `AllocService` has no
  preview method. `AT-FR-22-a` waits on this route.

## 202 `job_id` response

`paths/alloc.yaml` allows a 202 with `job_id` for a long run or upload.
`commit` and `path_b` are synchronous and return a `Plan`, so the routes can
only answer 200. A job-based answer needs a port method that starts a job and
returns its id.

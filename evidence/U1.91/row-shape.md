# U1.91 bookings list: assumed row shape

`GET /pending` (`getPending`) and `GET /status` (`getStatus`) in
`contracts/openapi/paths/read.yaml` return `{items: object[], next_cursor: string|null}`
with open `items` ("the LLD names no DTO for these views yet"). The generated type is
`Record<string, never>[]`, so the screen parses each item from `unknown` with one
parser: `toolaah-ui/src/screens/bookings_list/row.ts` (`parseRow`, `BookingRow`).
M26 and the wiring units should match this shape or correct it here.

## Fields

Names follow `Trade` in `contracts/openapi/core-v1.yaml`. Everything except the id is optional.
A field that is present with the wrong type makes the whole page a parse error
(`{kind: "parse"}`); `null` is treated as absent. i64 strings (money, `spot_usd_oz_e4`,
`qty.value`) are checked with `parseI64` from `src/lib`, so a value outside i64 is a parse error.

| Field | Type | Shown as |
|---|---|---|
| `id` | int64 (safe integer) | `data-booking-id`; React key |
| `trade_id` | int64 | fallback id when `id` is absent (the contract fixture `{"trade_id": 101}`) |
| `ref` | string | reference |
| `side` | `buy` \| `sell` | Buy / Sell |
| `pricing_type` | `FIXED_MCX` \| `UNFIXED_MCX_LATER` \| `OUTRIGHT` \| `SPOT_USD` | `pricingName` from `src/lib` (U1.88): Fixed (MCX) / Unfixed (MCX later) / Outright / Spot (USD) |
| `counterparty_id` | int64 | `#<id>` (no name field in the read rows) |
| `commodity_id` | int64 | `#<id>` |
| `qty` | `{value: string i64 at 1e-4, unit_code: string}` | `formatQty` from `src/lib` in the row's own unit at 4 places (`120.0000kg`); the read rows carry no commodity descriptor |
| `premium_paise`, `mcx_paise`, `gst_incl_price_paise` | Money (string i64 paise) | price presence only |
| `spot_usd_oz_e4` | DecimalE4 (string i64) | price presence only |
| `state` | string | explicit server state, shown as given |
| `allotment` | string | allotment (assumed name, not in `Trade`) |
| `do_number` | string | DO (assumed name, not in `Trade`) |
| `net_paise` | Money | net, `formatMoney` from `src/lib` (`₹12,34,567.89`, `−₹1,000`) (assumed name, not in `Trade`) |

Any missing value renders as `—`.

## Derived state (spec requirement 5, first match wins)

1. `state` present: used as given (an `INCOMPLETE` value gets the amber pill). It takes
   precedence over rule 2, so a row that carries `state` never hides allotment, DO or net,
   even with `mcx_paise` and no `premium_paise`.
2. `mcx_paise` present and `premium_paise` absent: INCOMPLETE, "Awaiting premium" (FR-68).
   Allotment, DO and net show `—` even when the row carries values.
3. `counterparty_id` absent: INCOMPLETE, "Counterparty missing" (FR-7).
4. None of `mcx_paise`, `premium_paise`, `gst_incl_price_paise`, `spot_usd_oz_e4`: INCOMPLETE,
   "Price missing" (FR-7). Rules 3 and 4 both apply when both are missing
   ("Counterparty missing · Price missing").
5. Otherwise complete ("Complete", plain `badge`).

Rows from `getPending` are always shown as INCOMPLETE, even with a server `state` or no
derived reason. INCOMPLETE rows are listed before complete rows; within each group,
pending rows come first, then status rows, in server order. A status row whose id is
already in the pending list is not shown twice.

## Paging

Both reads are called with `limit=50` (contract 1..200). "Load more" shows while either
`next_cursor` is non-null and fetches the next page of each read with a cursor. A page
is appended only when every requested page parsed; on any error nothing is appended.

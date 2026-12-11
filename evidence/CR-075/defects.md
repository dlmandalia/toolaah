# CR-075 defects: Receipts screen sends trade_id, brand and declared_weight

Base: origin/main 571911c. Issue #648, ruling-2044 (Lakshmana for Dipen, 06-12 21:0x IST).

## Open

| # | Gap | Owner |
|---|---|---|
| D-1 | The prototype (`design/prototype/screens/index.html`) has no Receipts entry form. The nearest screen, Stock import review (SCR-12), shows only pasted rows `bar, metal, weight, BK-P ref` and no brand or declared-weight entry. So the placement and labels of the new fields follow the existing `.formgrid` on the screen: one `Buy trade no.` input in its own `.formgrid` above the bar rows, and per row `Bar no.`, `Weight (<unit>)`, `Brand`, `Declared weight (<unit>)`, with the error lines `Enter a trade no. of 1 or more`, `Brand required` and `Enter a declared weight above 0, up to 4 decimals`, and `Trade not found` for a 404. This needs a `/ui-fidelity` decision. | `/ui-fidelity` reviewer, Dipen |

## Notes

- `npm run gen:api` was not needed. `toolaah-ui/src/api/gen/schema.d.ts` already carries `trade_id`, `brand`, `declared_weight` and the `404 NOT_FOUND` answer for `createReceipt`, and regenerating with the pinned openapi-typescript 7.13.0 gives identical output. `git diff --stat origin/main -- toolaah-ui/src/api/gen` prints nothing (see `linux.log`).
- Contract gaps found while building: none. `contracts/openapi/paths/stock.yaml` describes every field the screen sends, and `NOT_FOUND` (1003, http 404) is in `contracts/errors.toml`.

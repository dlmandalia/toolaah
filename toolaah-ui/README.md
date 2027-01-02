# toolaah-ui (CR-002, CR-207, CR-220)

Vite + React app. `src/routes.tsx` renders the `Shell` (`src/shell/`) with only
Overview live: it mounts `OverviewScreen` (`src/screens/overview/`) on
same-origin `GET /v1/status` and `GET /v1/pending`. Every other destination
shows the Shell's "Not built yet" panel. There is no login.

## Overview (CR-220)

`OverviewScreen` renders the prototype's Overview markup
(`design/prototype/screens/index.html`, `render()` for `Overview`): three
`article.panel` cards in `div.grid`, then `div.two` with "Needs your attention"
(`.row`s) and "Daily desk". Labels and button texts are fixed; every figure,
party and reference comes from the two reads below (GETs only, through
`src/api/client.ts`, every page followed by `next_cursor`, `limit=200`). The
buttons switch the Shell like the prototype's `go()`: "Fix rates" -> Reference
Rate Pending, "Prepare delivery" -> Deliveries, "Review import" -> Stock, "Open
today" -> Today (the Shell passes mounted screens `go` and its clock `now`).
While loading it shows `role="status"` "Loading overview"; on an error, a
`role="alert"` notice with Retry.

Both contract items are open objects (`contracts/openapi/paths/read.yaml`), so
the fields are UI-defined, as in `screens/dashboard/parse.ts`. The parser reads
the items whose `kind` it knows, skips other kinds, and reports any bad shape
(or a missing gold/silver position or desk) as the result-shape error. **Every
field below is not yet served by core**; until it is, the live Overview shows
that error.

| Overview figure | Read | Item / field |
|---|---|---|
| Gold remaining nominal: value `<remaining> <unit>` | `GET /v1/status` | `kind: "position"`, `commodity_code: "gold"`: `remaining_nominal` (decimal string), `unit_code` |
| Gold card note `Sales <s><unit> · purchases <p><unit>` | `GET /v1/status` | same item: `sales_nominal`, `purchases_nominal` (decimal strings) |
| Silver remaining nominal: value and note | `GET /v1/status` | `kind: "position"`, `commodity_code: "silver"`: same fields |
| Awaiting client receipt | `GET /v1/status` | `kind: "desk"`: `awaiting_receipt_count` (integer) |
| Daily desk `<n> sales · <n> purchases` | `GET /v1/status` | `kind: "desk"`: `sales_count`, `purchases_count` (integers) |
| Daily desk `Manual receipts: ₹…` | `GET /v1/status` | `kind: "desk"`: `manual_receipts_paise` (i64 string, paise; shown as `formatMoney`) |
| Daily desk date `07 Nov` | Shell clock | `now()` in Asia/Kolkata, the clock behind the header date line |
| Attention row `<n> bookings await Reference Rate` -> Fix rates | `GET /v1/pending` | `kind: "rate_pending"`: `booking_count` (integer) |
| Attention row `<ref> · Ready for allocation` / `<party> · <detail>` -> Prepare delivery | `GET /v1/pending` | `kind: "delivery_ready"`: `delivery_ref`, `party_name`, `detail` |
| Attention row `<n> stock import needs review` / `<detail>` -> Review import | `GET /v1/pending` | `kind: "stock_import"`: `import_count` (integer), `detail` |

Attention rows keep the order of the `GET /v1/pending` items. "Manual receipts"
touches payments, which v1 leaves out (`01-brd.md` §4); it stays as the
prototype shows it and is reported to Lakshmana (`evidence/CR-220/README.md`).

The FR-33 "Net position by party and period" table (`DashboardScreen`,
`src/screens/dashboard/`, `GET /v1/dashboard`, CR-207) is no longer mounted on
Overview, because the prototype's Overview has no such table. It stays in the
codebase with its loader and tests, unmounted, until the approver names its
destination (CR-220 Assumption 1).

## Serving from toolaah-core (CR-207)

The core image ships the production build (`dist/`) at
`/usr/local/share/toolaah-ui`, and `toolaah-core` serves it on `/` (client
routes get `index.html`, bundles live under `/assets/`); `/v1/*`, `/healthz`
and `/readyz` are unchanged. The image does not build the UI itself, so run
the build first, from `toolaah-ui/`:

```sh
npm ci && npm run build
```

then, from the repo root:

```sh
docker build -f deploy/images/toolaah-core/Dockerfile .
```

**Owners (04-lld/02-shared-files.md, 03-hld-modules.md M32):**
- Scaffold / package root: U0.9 (M00), completed here by CR-002
- Screens: M32 units (U1.87+ / U2.10, U2.36, U2.45)
- `src/api/gen/`: M00 codegen (U0.10) — never hand-edit
- `src/api/{client,conflict,sse}.ts`: slot stubs from U0.9 §2; feature units replace them


## Tests and generated API types (CR-004)

- `npm test` runs **vitest** with the **happy-dom** environment and
  `@testing-library/react` (Vite + React 19 unchanged).
- `src/api/gen/` is generated from `contracts/openapi/core-v1.yaml` (and the
  `paths/*.yaml` files it `$ref`s) by the **pinned** `openapi-typescript`
  version in `package.json`. Never hand-edit it.
- Regenerate: `npm run gen:api` (from `toolaah-ui/`).

# toolaah-ui (CR-002, CR-207, CR-220, CR-221)

Vite + React app. `src/routes.tsx` renders the `Shell` (`src/shell/`) with
these destinations live, all on same-origin GETs:
- Overview (`OverviewScreen`, `src/screens/overview/`, CR-220) on `GET /v1/status`
  and `GET /v1/pending`;
- Today, Gold Ledger, Silver Ledger, Reference Rate Pending, Contacts and the
  Delivery Dashboard content (CR-221, below) on the shared reads of
  `src/screens/desk/`: `GET /v1/status`, `GET /v1/pending` and `GET /v1/events`;
- the FR-33 table as a subview of Contacts, on `GET /v1/dashboard`.

The header "+ New booking" opens the New booking dialog. Received & Due,
Stock, Activity history and Settings still show the Shell's "Not built yet"
panel. There is no login.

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
`src/screens/dashboard/`, CR-207) lives as a subview of Contacts (CR-221,
Lakshmana ruling 2027-01-02), with its live loader `GET /v1/dashboard`
(`limit=200`, every `next_cursor`). Open it from the first party heading on
Contacts: the heading text is a same-looking link, so click it, or Tab to it and
press Enter. The table replaces the Contacts panels inside `#content`, focus
moves to its "Back to Contacts" button, and the nav stays on Contacts. "Back to
Contacts" (click or Enter) brings the panels back and returns focus to the
heading link. No destination or nav item is added.

## Today, ledgers, Reference Rate Pending, Contacts and dialogs (CR-221)

Each screen renders the prototype's `render()` markup for its page
(`design/prototype/screens/index.html`) with its labels, button texts, help and
notice texts fixed; every party, reference, date, figure and badge comes from
the reads. `src/screens/desk/reads.tsx` holds the reads: `ReadsProvider` (in
`src/routes.tsx`) reads `GET /v1/status`, `/v1/pending` and `/v1/events` when
the app starts, through `src/api/client.ts` (`limit=200`, every `next_cursor`
followed, the Overview's `allItems`/`callPage`). A screen that mounts reads its
keys again and keeps the last answer on screen until the new one arrives, so a
page switch renders at once. Each screen has a pure parser (`parse.ts`) that
reads the item kinds it knows, skips the rest, and reports a bad shape as the
result-shape error. While a read is loading the screen shows `role="status"`
"Loading …"; on an error or a bad shape, a `role="alert"` notice with Retry,
which reads again.

All these items are open objects in the contract (`contracts/openapi/paths/read.yaml`),
so the fields below are UI-defined. **Core serves none of these item kinds yet**
(`booking_party`, `ledger_booking`, `weight_account`, `party`,
`rate_pending_booking`, `delivery`, `activity`); until it does, on a live core
these screens list nothing (Contacts shows only "Add company or contact"), or
show the error alert where the read itself fails. The Overview ignores the new
kinds, so it renders the same. Amounts are i64 paise strings shown with
`formatMoney`; quantities are decimal strings shown as read; dates are
`YYYY-MM-DD` business dates and instants are RFC 3339, both shown in Asia/Kolkata.

Fixed form defaults that name no record stay as the prototype has them (the
booking quantity 120 and premium 600 and its notice, the gold selection 0.2,
the silver selection 30, the fixing quantity 30, the settlement part 0.4).
Every submit does what the prototype's handler does (close and/or show its
toast) and sends nothing: this slice adds no write path. The only writes are
`ContactsScreen`'s existing `patchParty` / `addPartyNumber`, through the
`ContactsClient` it is given; `src/routes.tsx` gives it a client that refuses
both (no live Contacts write client exists yet), so on the live app Save and
Add number show "Could not save. Please try again." and send nothing.

### Today (`src/screens/today/`)

| Figure | Read | Item / field |
|---|---|---|
| `Business date` default | Shell clock | `now()` as an Asia/Kolkata date; the list shows the items whose `business_date` equals the input (filtered in the UI) |
| Row time `10:20` | `GET /v1/events` | `kind: "activity"`: `at` (RFC 3339, shown as Asia/Kolkata `HH:MM`) |
| Row title `Sale BK-S-1042` / note | `GET /v1/events` | same item: `title`, `detail` |
| Row badge `Reference Rate fixed` (`.badge`, `.badge.amber`) | `GET /v1/events` | same item: `badge`, `badge_tone` (`ok` or `amber`) |
| Row amount `₹12,00,000` | `GET /v1/events` | same item: `amount_paise` (when it has no `badge`) |

### Gold Ledger and Silver Ledger (`src/screens/ledger/`)

| Figure | Read | Item / field |
|---|---|---|
| Panel per booking (gold: "Gold sales · customer-wise" for `SALE`, "Gold purchases · supplier-wise" for `PURCHASE`; silver: one `#ledgerRows` panel each) | `GET /v1/status` | `kind: "ledger_booking"`: `commodity_code`, `direction`, in API order |
| Legal company, nickname, booking reference | `GET /v1/status` | same item: `party_name`, `nickname`, `booking_ref` |
| Booked / selected / confirmed / available nominal (`1.000kg`, `120.000 kg`) | `GET /v1/status` | same item: `booked_nominal`, `selected_nominal`, `confirmed_nominal`, `available_nominal`, `unit_code` |
| `Reference Rate ₹1,42,500/10g · premium −₹500/10g · net ₹1,42,000/10g`; silver `7 Nov · Reference Rate ₹94,000/kg + premium ₹600` | `GET /v1/status` | same item: `reference_rate_paise`, `premium_paise`, `rate_basis`, `booking_date`; net = rate + premium |
| Silver badge `Pricing fixed` | `GET /v1/status` | same item: `pricing_status`, `pricing_tone` (`ok` or `amber`) |
| Gold `Ten planned 100g units.` | `GET /v1/status` | same item: `planned_units` (words up to twelve), `planned_unit` |
| Gold purchase `· Supplier receipt pending` | `GET /v1/status` | same item: `receipt_status` |
| Silver selection form `Nominal kg` max, gold selection dialog max | `GET /v1/status` | same item: `available_nominal` |
| Silver weight account cards `CUSTOMER weight account 0.600 kg` and notes | `GET /v1/status` | `kind: "weight_account"`, `commodity_code: "silver"`: `account_side`, `balance_nominal`, `unit_code`, `party_name` |
| Search company / Direction | UI only | filter the silver booking panels on `party_name` or `nickname` (case-insensitive) and `direction` |

### Reference Rate Pending (`src/screens/rate_pending/`)

| Figure | Read | Item / field |
|---|---|---|
| Panel heading `BK-S-1048 · Shree Metals Pvt Ltd` | `GET /v1/pending` | `kind: "rate_pending_booking"`: `booking_ref`, `party_name` |
| `Silver · 60kg unfixed · agreed premium ₹600/kg` | `GET /v1/pending` | same item: `commodity_code`, `unfixed_nominal`, `unit_code`, `premium_paise`, `rate_basis` |
| `Confirmed Reference Rate ₹/kg` default | `GET /v1/pending` | same item: `last_reference_rate_paise` (in rupees) |
| `Quantity to fix kg` max | `GET /v1/pending` | same item: `unfixed_nominal` |
| Preview toast `30kg fixed + 30kg pending = original 60kg` | form + read | the quantity input and `unfixed_nominal` |

The rate input also has `step="0.01"`: with the prototype's `min="0.01"` and
the default step 1, its `94000` fails step validation and the prototype's own
"Preview and fix" never toasts. The attribute changes no pixel.

### Delivery Dashboard content (`src/screens/deliveries/`)

Rendered because the Settle weight and shortfall dialogs open from it; the
`page-deliveries` states and its Documents and Confirm receipt dialogs are #1021's.

| Figure | Read | Item / field |
|---|---|---|
| Heading, `DL-2041 · Secure Logistics · SCR-10` | `GET /v1/pending` | `kind: "delivery"`: `party_name`, `delivery_ref`, `logistics_name` |
| Badge `Awaiting client receipt` / `Receipt confirmed` | `GET /v1/pending` | same item: `receipt_confirmed` |
| `30.000kg / 1 peti`, `Not allocated`, `0.000kg` | `GET /v1/pending` | same item: `selected_nominal`, `selected_units`, `allocated_actual` (null: "Not allocated"), `confirmed_nominal`, `unit_code` |
| `BK-S-1042 · Reference Rate ₹94,000/kg + ₹600 premium` | `GET /v1/pending` | same item: `booking_ref`, `reference_rate_paise`, `rate_basis`, `premium_paise` |
| `Manual amount left ₹16,38,000 · as of 7 Nov, 13:15. Known shortfall: …` | `GET /v1/pending` | same item: `amount_left_paise`, `amount_as_of`, `shortfall_decision_recorded` |

"Allocate bars" goes to Stock and "Activity history" to Activity history.

### Contacts (`src/screens/contacts/`)

`LiveContacts` renders the existing `ContactsScreen` on these items. The
WhatsApp number input and "Add number" are in the edit form that "Edit" opens.
"Add company or contact" shows the prototype's toast.

| Figure | Read | Item / field |
|---|---|---|
| Party panel, heading, `<small>nickname</small>` | `GET /v1/status` | `kind: "party"`: the generated `Party` fields (`id`, `version`, `code`, `display_name`, `legal_entity_id`, `tds_rate_bp`, `roles`), `is_nickname` |
| Line under the heading (party without legal companies) | `GET /v1/status` | same item: `note` |
| `details` per legal company: summary `Shree Metals Pvt Ltd · CUSTOMER`, its line, open or not | `GET /v1/status` | same item: `companies[]`: `legal_name`, `relationship`, `note`, `open` |
| WhatsApp rows `Trade desk · +91 90000 00001` / purpose, with Edit (in the first company) | `GET /v1/status` | same item: `numbers[]`, `number_labels[]` (`wa_number`, `label`, `purpose`); a number without a label shows `WhatsApp · <number>` |
| Other contact rows `Accounts · accounts@example.test` / purpose / badge | `GET /v1/status` | same item: `companies[].rows[]`: `label`, `address`, `purpose`, `badge` |

### Dialogs

| Dialog | Figure | Read | Item / field |
|---|---|---|---|
| New booking · SCR-07 (header "+ New booking", Gold "Edit / create gold booking", Silver "Edit booking") | Nickname options; Legal company options of the chosen nickname | `GET /v1/status` | `kind: "booking_party"`: `nickname`, `legal_names[]` |
| New booking · SCR-07 | `Booking date` default | Shell clock | Asia/Kolkata date |
| Gold delivery selection · SCR-08 | Quantity max; `100g planned units` | `GET /v1/status` | the booking's `available_nominal`, `planned_unit` |
| Gold delivery selection · SCR-08 / silver selection form | `Business date` default | Shell clock | Asia/Kolkata date |
| Weight history · SCR-15 | `<party> · CUSTOMER`, `customer owes us 0.600kg`, quantity max | `GET /v1/status` | the first silver `weight_account`: `party_name`, `account_side`, `balance_nominal`, `unit_code` |
| Weight history · SCR-15 | History steps `6 Nov · Delivery DL-2038 · +0.600kg carried` | `GET /v1/status` | same item: `history[]` (`date`, `detail`) |
| Settle weight difference · SCR-14 | `<party> · CUSTOMER · DL-2041`, Nominal, Actual, Difference, the notice | `GET /v1/pending` | the delivery's `party_name`, `account_side`, `delivery_ref`, `nominal_weight`, `actual_weight` (difference = actual − nominal) |
| Settle weight difference · SCR-14 | `#rate` default | `GET /v1/pending` | the delivery's `reference_rate_paise` + `premium_paise`, in rupees |
| Settle weight difference · SCR-14 | `#priced` bounds, `#projection`, `Opening account: customer owes us 0.600kg` | `GET /v1/pending` | difference and `opening_weight`; `settle.ts` is the prototype's `setMode()`/`calc()` on them |
| Release despite known shortfall · SCR-17 | `DL-2041 · Shree Metals Pvt Ltd` | `GET /v1/pending` | the delivery's `delivery_ref`, `party_name` |

Reported to Lakshmana (kept as the prototype shows them; payments are out of
v1, `01-brd.md` §4, and no email channel is in the BRD/PRD): the whole
shortfall dialog, Today's "Customer receipt" and "Supplier payment" rows, the
Deliveries "Manual amount left … Known shortfall" notice and payment help line,
and the Contacts "Accounts · accounts@example.test" email row
(`evidence/CR-221/README.md`).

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

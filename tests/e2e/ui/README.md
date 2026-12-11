# tests/e2e/ui: U3.03 browser e2e (M36)

Written by the holdout-writer role only (04-lld/03-w3.md §1.2; ADR-024 ruling on #169). Builders do not edit this folder.

This is its own Node package. Playwright is pinned to 1.65.1, the same as `tools/ui-fidelity`.

```
npm --prefix tests/e2e/ui ci
npx --prefix tests/e2e/ui playwright install chromium
npm --prefix tests/e2e/ui test       # the three flows (project "flows")
npm --prefix tests/e2e/ui run names  # element names resolve in the prototype
```

## Flows

| file | AT | what it checks |
|---|---|---|
| `specs/save.spec.mjs` | AT-NFR-2-a, FR-1 | the UI opens with no login; the save is committed, shown again and persisted; the headers are If-Match / Idempotency-Key / `X-Source: ui` with no token; kg and rupees go on the wire as e4 and paise strings; a double-click commits once |
| `specs/conflict.spec.mjs` | AT-FR-10-a | a stale save gets 409 VERSION_STALE (2001), the user sees the conflict, and 0 writes happen; the UI does not retry on its own; reopening shows the other save, and the next save uses the new version |
| `specs/reallot.spec.mjs` | AT-FR-22-a | an edit after allocation re-allots, and the impact appears on another page within 3 s with no reload, over SSE; with SSE dropped, the same happens through GET polling with a median gap of 250 ms or less; the save after DONE sends the bumped ETag |

Element names come from `design/prototype/screens/index.html`. They are all in one place, `lib/names.mjs`.

## Inputs

These are read by the test runner only. They are listed in `lib/env.mjs`.

- `TOOLAAH_UI_URL`: the UI entry URL. If it is unset, the tests use the prototype file, which is the red stub.
- `TOOLAAH_CORE_URL`: the core address. The default is `http://127.0.0.1:18080`.
- `TOOLAAH_E2E_COUNTERPARTY_ID` and `TOOLAAH_E2E_COMMODITY_ID`: the ids used to create throwaway trades. The defaults are 7 and 1.
- `TOOLAAH_E2E_LEDGER`: the ledger the trades appear on. The default is `Silver Ledger`.
- `TOOLAAH_E2E_REALLOT_TRADE_ID`: a trade that is already allocated and is shown on the Delivery Dashboard. The full-stack run seeds it.
- `TOOLAAH_E2E_REALLOT_QTY_STEP_KG`: the qty step that forces a visible re-allot. The default is 30.

## Numbers

Each test asserts only the contract's hard limits on a single sample: save 1.5 s, and re-allot visible 3 s. The measured values are recorded as test annotations.

The NFR-2 p95/p99 gate (save p95 240 ms and p99 300 ms; re-allot p95 about 680 ms with a 1.5 s cap) is measured from the M35 clock points with n >= 200 (U3.02c). It is not measured from Playwright timings.

## Not here yet

The full-stack run on `compose.test.yml` and `evidence/U3.03/**` (`linux.log`, `windows.log`, `summary.json`) come in a follow-up, after U2.00 and the UI screens merge.

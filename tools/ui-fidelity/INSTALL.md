# Install UI fidelity gate

This folder is a drop-in. Copy its contents into the **build repo root** so these paths exist:

- `.claude/skills/kitchen-ui-fidelity-gate/SKILL.md`
- `.claude/commands/ui-fidelity.md`
- `tools/ui-fidelity/` (`fidelity.mjs`, `package.json`, `package-lock.json`, `fidelity.config.example.json`)

Then copy `ci/ui-fidelity.yml` to `.github/workflows/ui-fidelity.yml`.

## Once
1. `tools/ui-fidelity/fidelity.config.json` exists (edit it; the example is beside it). Set `prototypeBase` to the pinned prototype in this repo (now `design/prototype/screens`; mockup PNGs are in `design/prototype/original-mockups`). Set `appBase` to the built app (URL or file path). List every screen and state.
2. Pin the prototype by commit. Do not diff against a copy on a laptop.
3. `cd tools/ui-fidelity && npm ci`. In CI the workflow uses `mcr.microsoft.com/playwright:v1.65.1-noble` (browsers already present).
4. If the app is not static files, add a "start the built app" step in `.github/workflows/ui-fidelity.yml` before the gate (same host/port as `appBase`).
5. On Windows, do not run the gate on native Win32 Chrome. Use the same Linux container, WSL, or Docker image as CI, or font and antialias differences will fail identical UIs.

## Run
`node tools/ui-fidelity/fidelity.mjs tools/ui-fidelity/fidelity.config.json fidelity-out`

To check the gate against itself (prototype vs the same files): keep each screen's `app` as `/` or the html file, set `appBase` to the same folder as `prototypeBase`, and run from the **repo root**. The script turns a file-path `/` into that folder's `index.html`. Do not pre-resolve `/` with `path.resolve` — on Windows that becomes `C:\`.

Exit 0 = PASS, 1 = FAIL, 2 = setup error. CI uploads `fidelity-out/` (report + diff PNGs) and fails the PR on a non-zero exit.

## Fail and continue
If anything inside a case throws (navigation, an action, the screenshot or axe), that case is recorded as `**FAIL**` in the same row shape as a compared case, with the error in the pixel-diff note: `100.000% (error: <side> <action> <selector>: <message>) | 0 | 0 | **FAIL**` (100% = not compared; the token and axe counts are 0 because nothing was measured), the line is printed to the console, and the run goes on to the next case. The report lists every case, one results row per `<screen>__<breakpoint>__<state>` id. The token-mismatch and axe tables name the case as `<screen> / <breakpoint> / <state>`, so the results table is the only place with one row per id. Any failure makes the exit code 1; 2 is kept for setup errors only (unreadable or invalid config, a missing fixture file, browser launch). Timeouts are Playwright's defaults, so a missing selector costs 30 s before the case fails.

## Per-side actions (CR-220)
The same `actions` run on the prototype and the app, unless a side has its own list:
- Config-level `prototypeActions` / `appActions` run first, on that side only, before every state's actions.
- A state-level `prototypeActions` / `appActions`, if present, replaces that state's `actions` for that side. Otherwise `actions` runs on both sides.

Selection is in `actions.mjs`; `npm test` (in this folder) covers it and fail-and-continue.

## Login screen omitted (v1 has no login)
v1 has no sign-in and is tailnet-only (`01-brd.md:7`, `03-hld.md:101`, CR-220), so the prototype's obsolete `login` screen is the only screen left out of `fidelity.config.json` (see its `_login_omitted` key). Config-level `prototypeActions` click `#loginForm button[type=submit]` so the prototype passes through its own login, then remove the now-hidden `#login` section from the prototype DOM. That removal is part of omitting the login screen, not a mask: the section is `display:none` after submit, so no pixels change, but it would otherwise count in the `h1`, `button`, `input`, `label`, `.panel` and `.eyebrow` token counts. The built app never gets a `#loginForm` action: it opens at `/` on Overview and states navigate with its own `#nav`, header and content buttons.

## Manual receipts paragraph omitted (payments are outside v1)
Payments are outside v1 (`01-brd.md` §4), and the Lakshmana ruling of ADR-052 (2027-01-02, addendum on #1017 PR #1026) removes the Overview's Daily desk "Manual receipts" line from the v1 app (CR-222). So the config-level `prototypeActions` have one more `eval`, right after the `#login` removal: it removes the `<p>` (a direct child of a `#content article.panel`) whose text starts with `Manual receipts:` in the panel whose `h2` starts with "Daily desk", and only that paragraph. It is a no-op when the paragraph is absent.
- It runs before every state, but only changes the prototype's Overview. It affects the 28 `page-overview` cases and, because they show the Overview behind the modal, the 14 `dialogs/new-booking` and `dialogs/new-booking-focus-field` cases (`dialogs/new-booking*`). Every other state's first action calls the prototype's `go()`, which renders `#content` again.
- It is not a mask: the paragraph is removed from the DOM on the prototype side, the same way as the login section, and nothing is painted over. No threshold, mask, breakpoint, token selector, state or action changes.
- It follows the ADR-052 ruling and the existing v1 scope exclusion. It claims no separate Dipen approval.

## App-side fixture and clock
CI serves `toolaah-ui/dist` with `vite preview` and no core, so on the app side only the gate:
- answers same-origin `/v1/*` requests through Playwright request interception (`page.route`) from `appFixture` (`fixtures/v1.json`, resolved next to the config): a JSON object of path -> 200 body, matched on the path without the query. Any other `/v1/*` path gets a 404 problem. The file holds the prototype's figures (field maps: `toolaah-ui/README.md`) for these reads, one page each (`next_cursor: null`):
  - `GET /v1/status`: the Overview's `position` and `desk` items (CR-220; no `manual_receipts_paise` since CR-222), for CR-221 the New booking options (`booking_party`, also the Received & Due company options), the Gold and Silver Ledger bookings (`ledger_booking`) and weight accounts (`weight_account`), and the Contacts parties (`party`), and for CR-222 the Stock bars (`stock_bar`) and the Settings business values (`business_settings`).
  - `GET /v1/pending`: the Overview's `rate_pending`, `delivery_ready` and `stock_import` items (CR-220), for CR-221 the Reference Rate Pending bookings (`rate_pending_booking`) and the Delivery Dashboard delivery (`delivery`; CR-222 adds its `bar_ref`, used by the Documents, Confirm receipt and Activity history states), and for CR-222 the Stock Supplier receipt (`supplier_receipt`).
  - `GET /v1/events`: the Today activity rows (`activity`, CR-221), and for CR-222 the Received & Due history (`money_entry`) and the Activity history audit record (`audit`).
  - `GET /v1/dashboard`: rows for the FR-33 table, the Contacts subview (CR-221). No gate state opens it.

  The Overview reads only its own kinds, so the CR-221 items do not change what it renders.
- fixes the browser clock at `appClock` (`2026-11-07T10:00:00+05:30`) with Playwright's clock API before the app loads, so the Shell's date line reads `Saturday, 7 November 2026 · IST` like the prototype's static header.

No product code reads the fixture or knows about the gate. The prototype is a `file://` page, so the interception never matches it; its header date is static text.

A deliberate deviation needs this PR line, then the prototype updated and a re-run:
`UI-DEVIATION: <screen>/<breakpoint>/<state> — <what> — approved Dipen <YYYY-MM-DD> (<msg link>)`

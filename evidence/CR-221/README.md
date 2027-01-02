# CR-221 evidence: Today, Gold and Silver Ledgers, Reference Rate Pending, Contacts and the booking dialogs

Local runs are on the WSL2 host (Ubuntu on Windows, kernel `6.6.87.2-microsoft-standard-WSL2`), from the
job worktree on branch `factory/471-cr-221-ui-today`. The Windows logs come from native Windows
(`Microsoft Windows NT 10.0.26300.0`, node `v24.15.0`) via `powershell.exe -NoProfile -NonInteractive`.
Nothing opened a window on the desktop. The gate itself ran only in WSL, as `tools/ui-fidelity/INSTALL.md`
requires. No core, PostgreSQL or container was used: the app-side `/v1/*` answers come from the gate's fixture.

The gate (`gate.log`, `report.md`, `failures.md`), `ui-fidelity-test.log` and `app-check.log` ran at `490db38b`.
The product code has not changed since: `aa67dfb1` only changes example values in doc comments of
`toolaah-ui/src/screens/desk/format.ts` (`npm run build` gives the same bundle, `assets/index-CHo9hJDk.js`), and
`4982b5a7` moves the live Contacts / FR-33 test file from `tests/contacts/` to `tests/contacts_page/`. The UI test
and build logs (Linux and Windows) ran at `4982b5a7`. Each log names its commit in its first line; `checks.log`
names its own.

| Log | Command | What it shows |
|---|---|---|
| `gate.log` | `node tools/ui-fidelity/fidelity.mjs <config> fidelity-out` from the repo root, with `toolaah-ui/dist` (`npm ci && npm run build`) served by `npx vite preview --port 9810 --strictPort` and no core | The gate finishes all 490 cases (70 states x 7 breakpoints). It prints one line per case that threw (91, all #1021 states whose selectors do not exist in the app yet), then `FAIL: 266/490 cases pass` and `exit code: 1`. Run time: `real 76m32s`. |
| `report.md` | verbatim copy of `fidelity-out/report.md` from that run | 490 case rows, one per `<screen>__<breakpoint>__<state>` id. All 28 `page-overview` rows and all 210 #1020 rows are `PASS` with 0 token mismatches and 0 axe fails: every `page-today`, `page-gold-ledger`, `page-silver-ledger`, `page-reference-rate-pending` and `page-contacts` row, every `dialogs__<bp>__{new-booking,new-booking-focus-field,gold-select-inline,gold-select-dialog-source,silver-select-inline,weight-history,settle-weight,settle-weight-focus,payment-shortfall}` row and every `error-and-after-action__<bp>__contacts-add-toast` row, each with a 0 px diff. The 28 `page-deliveries` rows (#1021) also pass. |
| `failures.md` | `python3 evidence/CR-221/map-failures.py evidence/CR-221/report.md evidence/CR-221/failures.md` | All 224 `**FAIL**` rows map to #1021 states; 0 blocking (no `page-overview` or #1020 failure, nothing unmapped) and 0 missing case rows, so the script exited 0. It exits 1 on a `page-overview`, #1020 or unmapped failure (checked by flipping a `page-today` row to FAIL in a copy: `blocking=1`, exit 1). |
| `ui-test.log` | `cd toolaah-ui && npm test -- --reporter=verbose` (Linux) | 54 files, 530 tests pass, each listed by name, including the new `tests/{today,ledger,rate_pending,deliveries,booking}` files, `tests/contacts_page/contacts_page.test.tsx` (the live Contacts and FR-33 subview tests), `tests/dashboard/at_fr_33_a.test.tsx`, `tests/overview/*` and `tests/shell/AT-FR-1-a.test.tsx`. |
| `ui-build.log` | `cd toolaah-ui && npm run build` (Linux) | `vite build` succeeds. |
| `windows-ui-test.log` | `cd toolaah-ui && npm test -- --reporter=verbose` (Windows) | 54 files, 530 tests pass, each listed by name. |
| `windows-ui-build.log` | `cd toolaah-ui && npm run build` (Windows) | `vite build` succeeds. |
| `ui-fidelity-test.log` | `cd tools/ui-fidelity && npm test` (Linux) | 6 pass. No `tools/ui-fidelity/*.mjs` file changed in this job (only `fixtures/v1.json` and `INSTALL.md`), so no gate test was added. |
| `app-check.log` | `node evidence/CR-221/app-check.cjs http://localhost:9810/` (built app, gate fixture and clock, real mouse and keyboard in Chromium) | The FR-33 subview opens from the Contacts heading link by click and by Tab (4 presses from the Contacts nav button) + Enter, reads `GET /v1/dashboard?limit=200`, keeps Contacts as `aria-current="page"`, and moves focus to "Back to Contacts"; "Back to Contacts" by click and by Enter brings the two Contacts panels back and returns focus to the link. "+ New booking" opens `dialog#modal` with `#modalTitle` "New booking · SCR-07". There is no `input[type=password]`. A part-priced settlement saves and toasts. Every `/v1` request is a GET. |
| `checks.log` | `bash /mnt/c/toolaah/factory/checks.sh` from the worktree | The full factory checks at `c93993dc` (this branch after merging `origin/main`): `toolaah checks passed`, exit 0. The run before it, at the same commit, failed only `cr_214_pc_boot::tests_static::s11_pg_init_selftest_root_cases` (another job's test, outside this job's paths; it passes on its own and in the rerun), under a host load average near 20. |

For the Windows run, `git archive 4982b5a7 toolaah-ui contracts` was unpacked to
`C:\toolaah-wt\471-cr-221-ui-today-winrun` (the UI tests read `contracts/` fixtures), `npm ci` was run there,
the logs were captured with `NO_COLOR=1`, and then the folder was removed.

**Gate config for the local run.** Port 5173 on this host may be held by another job, so the app was served on
the job port 9810. `<config>` is `tools/ui-fidelity/fidelity.config.json` with two changes: `appBase` is
`http://localhost:9810`, and `appFixture` is an absolute path, because the copy lived outside the folder.
Nothing else differs. In particular `thresholds`, `breakpoints`, `mask`, `tokenSelectors`, the states and the
actions are the same, and `git diff origin/main -- tools/ui-fidelity/fidelity.config.json .github/workflows` is
empty.

## What still fails (all #1021 states)
- `page-received-and-due`, `page-stock`, `page-activity-history` and `page-settings` fail all 4 states at all 7
  breakpoints on a visual diff: the app shows "Not built yet" (#1021).
- `dialogs/documents` and `dialogs/confirm-receipt`: the Deliveries buttons render (this job renders the Deliveries
  content for the Settle weight and shortfall dialogs), but their dialogs are #1021's, so nothing opens and the
  visual diff fails. `dialogs/supplier-receipt` and `dialogs/api-key-created` fail on an action error (no Stock
  or Settings content yet).
- `error-and-after-action`: every state except `contacts-add-toast` fails (#1021). `shortfall-decision-recorded`
  runs (the SCR-17 dialog records and toasts) but the Deliveries page does not change to "dealer decision
  recorded" (#1021). The other 11 fail on an action error, because their Stock, Settings or Documents selectors
  do not exist yet. With `supplier-receipt` and `api-key-created` that is 13 states x 7 = 91 action-error cases,
  at about 30 s each (Playwright's default action timeout,
  unchanged), roughly 45 of the 76 minutes. Each case and its note is listed in `failures.md`.

`page-overview/*/focus-nav` still passes with 597-605 px (0.038%-0.095%, under the unchanged 0.1% limit), as in
CR-220 (the focus ring on the active nav button). Every #1020 case has a 0 px diff.

## Reported to Lakshmana (Assumption 3 and CI)
These states show features that v1 leaves out. They are kept exactly as the prototype shows them, read from
the UI-defined fields in `toolaah-ui/README.md`, and reported here and in the PR rather than dropped or changed.
Each state is named as `screen / breakpoints / state` (all 7 breakpoints: desktop, laptop, tablet-l, tablet,
phone-l, mobile, mobile-s).
- **`dialogs / all 7 breakpoints / payment-shortfall`: the whole "Release despite known shortfall · SCR-17"
  dialog.** A known payment shortfall is payment/credit, out of v1 (`01-brd.md` §4: "Out: payment/credit
  (ph.6)"). Its submit only closes and shows the prototype's toast.
- **`page-today / all 7 breakpoints / default`, `page-today / all 7 breakpoints / hover-primary`,
  `page-today / all 7 breakpoints / hover-nav`, `page-today / all 7 breakpoints / focus-nav`: the "12:40 ·
  Customer receipt … ₹12,00,000" and "13:00 · Supplier payment … ₹5,00,000" rows.** Payments are out of v1
  (`01-brd.md` §4). They are `activity` items with `amount_paise` on `GET /v1/events`.
- **`page-contacts / all 7 breakpoints / default`, `page-contacts / all 7 breakpoints / hover-primary`,
  `page-contacts / all 7 breakpoints / hover-nav`, `page-contacts / all 7 breakpoints / focus-nav`, and
  `error-and-after-action / all 7 breakpoints / contacts-add-toast`: the "Accounts · accounts@example.test ·
  Delivery documents by email · Preferred for delivery" row.** Neither `01-brd.md` nor `02-prd.md` has an
  email channel. It is a `companies[].rows[]` entry of the `party` item.
- **`dialogs / all 7 breakpoints / settle-weight`, `dialogs / all 7 breakpoints / settle-weight-focus`,
  `dialogs / all 7 breakpoints / payment-shortfall` (behind the modal), and the #1021 `page-deliveries`
  states: the Deliveries notice "Manual amount left ₹16,38,000 · as of 7 Nov, 13:15. Known shortfall:
  explicit release decision required." and the help line "Missing payment information remains UNKNOWN …".**
  Payment/credit, out of v1. The amount and time come from the `delivery` item of `GET /v1/pending`.
- **`page-reference-rate-pending / all 7 breakpoints / default` (and its other 3 states): the prototype's own
  "Preview and fix" cannot submit.** Its rate input (`value="94000" min="0.01"`, default step 1) fails HTML
  step validation, so the prototype never shows its preview toast. The built app adds `step="0.01"` (no pixel
  changes) so the handler runs and shows the prototype's text.
- **Non-persisting submits (Assumption 1).** Every dialog and form submit in this slice closes and/or shows the
  prototype's toast and sends nothing; this job adds no write path. The Contacts edit form's existing
  `patchParty` / `addPartyNumber` writes have no live client on `origin/main`, and adding one would be a new
  write path (AC 7), so the mounted Contacts refuses them ("Could not save. Please try again.", nothing
  sent). Whether that is acceptable in v1 is for the approver.
- **CI time budget.** `.github/workflows/ui-fidelity.yml` has `timeout-minutes: 30`. The local full run took
  76 minutes (`real 76m32s`), mostly the #1021 cases whose selectors do not exist yet (30 s each, Playwright's
  default). CI will likely hit the job timeout before `report.md` is written. This job may not edit `.github/workflows/**`
  or change timeouts, so this is reported rather than changed.

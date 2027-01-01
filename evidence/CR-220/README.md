# CR-220 evidence: ui-fidelity for the no-login UI, shell and Overview

Local runs are on the WSL2 host (Ubuntu on Windows, kernel `6.6.87.2-microsoft-standard-WSL2`), from the
job worktree on branch `factory/468-cr-220-ui-fidelity`. The Windows logs come from native Windows
(`Microsoft Windows NT 10.0.26300.0`, `C:\Program Files\nodejs`) via `powershell.exe -NoProfile
-NonInteractive`. Nothing opened a window on the desktop. The gate itself ran only in WSL, as
`tools/ui-fidelity/INSTALL.md` requires. No core, PostgreSQL or container was used: the app-side `/v1/*`
answers come from the gate's fixture.

Every log was taken at `511be0da` (`checks.log` names its own commit in its header).

| Log | Command | What it shows |
|---|---|---|
| `gate.log` | `node tools/ui-fidelity/fidelity.mjs <config> fidelity-out` from the repo root, with `toolaah-ui/dist` served by `npx vite preview --port 5140 --strictPort` and no core | The gate finishes all 490 cases (70 states x 7 breakpoints). It prints one line per case that threw, then `FAIL: 28/490 cases pass` and `exit code: 1`. Run time: `real 103m46s`. |
| `report.md` | verbatim copy of `fidelity-out/report.md` from that run | 490 case rows. All 28 `page-overview__<bp>__{default,hover-primary,hover-nav,focus-nav}` rows are `PASS` with 0 token mismatches and 0 axe fails. |
| `failures.md` | `python3 evidence/CR-220/map-failures.py evidence/CR-220/report.md evidence/CR-220/failures.md` | All 462 `**FAIL**` rows, each mapped to #1020 (210) or #1021 (252). 0 unmapped. The script exits 1 if any failure is unmapped or any `page-overview` row is not `PASS`; here it exited 0. |
| `ui-test.log` | `cd toolaah-ui && npm test` (Linux) | 47 files, 490 tests pass, including `tests/overview/overview.test.tsx` and `tests/shell/AT-FR-1-a.test.tsx`. |
| `ui-build.log` | `cd toolaah-ui && npm run build` (Linux) | `vite build` succeeds. |
| `windows-ui-test.log` | `cd toolaah-ui && npm test` (Windows) | 47 files, 490 tests pass. |
| `windows-ui-build.log` | `cd toolaah-ui && npm run build` (Windows) | `vite build` succeeds. |
| `ui-fidelity-test.log` | `cd tools/ui-fidelity && npm test` (Linux) | 6 pass: per-side action selection, and a missing app selector that is recorded as FAIL while later cases still run (exit 1). Also all-pass exits 0, and a bad config exits 2. It launches the gate, so it runs on Linux only (INSTALL.md). |
| `overview-nav.log` | `node evidence/CR-220/overview-nav-check.cjs http://localhost:5140/` (built app, gate fixture and clock) | Overview shows `2.400 kg`, `180.000 kg`, `3` and the date `Saturday, 7 November 2026 · IST`. "Fix rates", "Prepare delivery", "Review import" and "Open today" set `#title` to "Reference Rate Pending", "Deliveries", "Stock" and "Today". The only requests are `GET /v1/status?limit=200` and `GET /v1/pending?limit=200`. |
| `checks.log` | `bash /mnt/c/toolaah/factory/checks.sh` from the worktree | The full factory checks. |

For the Windows run, `git archive 511be0da toolaah-ui contracts` was unpacked to
`C:\toolaah-wt\468-cr-220-ui-fidelity-winrun` (the UI tests read `contracts/` fixtures), `npm ci` was run there,
the logs were captured, and then the folder was removed.

**Gate config for the local run.** Port 5173 on this host is held by another process, so the app was served
on the job port 5140. `<config>` is `tools/ui-fidelity/fidelity.config.json` with two changes: `appBase` is
`http://localhost:5140`, and `appFixture` is an absolute path, because the copy lived outside the folder.
Nothing else differs. In particular `thresholds`, `breakpoints`, `mask`, `tokenSelectors`, the states and
the actions are the same.

## What still fails (all assigned by the ruling)
- Every `page-*` destination except Overview fails all 4 states at all 7 breakpoints, on a visual diff (the
  app shows "Not built yet"): Today, Gold Ledger, Silver Ledger and Reference Rate Pending go to #1020. Delivery
  Dashboard, Received & Due, Stock, Activity history and Settings go to #1021. Contacts goes to #1020.
- `dialogs/new-booking` fails on a visual diff, because the header button opens no dialog yet (#1020). Every other
  `dialogs` and `error-and-after-action` state fails on an action error, because its `#content`/`dialog` selector
  does not exist in the app yet. That is 25 states x 7 = 175 cases, about 30 s each (Playwright's default action
  timeout, unchanged), so roughly 88 of the 103 minutes. Each state's issue is listed in `failures.md`.
- One extra action error was caused by the run, not the app: `page-today__desktop__hover-primary` timed out
  clicking `#nav button:text-is("Today")`. At 20:55:32, 14 s after the gate started, the `ui-build.log` capture
  ran `npm run build`, which empties `dist/` (`emptyOutDir`) while `vite preview` is serving it. That case's page
  load fell in that window and got no app. The other 27 `page-today` cases (and the first run of this gate at
  `9d69041a`, with no parallel build) failed only on the visual diff. It is a #1020 state either way.

`page-overview/*/focus-nav` passes with 597-605 px (0.038%-0.095%, under the unchanged 0.1% limit). The
difference is the focus ring on the active nav button. The prototype's login click was a mouse click, so the
later script `focus()` does not match `:focus-visible` there. The app has no login click, so its programmatic
focus shows the ring. No mask or action was added for it.

## Reported to Lakshmana (Assumption 3 and CI)
- **`page-overview` / all 7 breakpoints / `default`, `hover-primary`, `hover-nav`, `focus-nav`: "Daily desk ·
  Manual receipts: ₹12,00,000".** Payments are out of v1 (`01-brd.md` §4, phase 6). The figure is kept as the
  prototype shows it. It is read from the parsed `GET /v1/status` desk field `manual_receipts_paise`, which core
  does not serve yet, and reported here and in the PR rather than dropped.
- **FR-33 dashboard table.** It leaves Overview, because the prototype's Overview has none. `DashboardScreen` is
  kept and tested but unmounted. It needs a destination (Assumption 1).
- **CI time budget.** `.github/workflows/ui-fidelity.yml` has `timeout-minutes: 30`. With fail-and-continue,
  the local full run took 103 minutes, mostly the 175 action-error cases at 30 s each. CI will likely hit the job
  timeout before `report.md` is written. This job may not edit `.github/workflows/**` (owned by #1013) or change
  timeouts, so this is reported rather than changed. The check stays red either way until #1021.

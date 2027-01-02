# CR-222 evidence: Received & Due, Stock, Activity history, Settings, the Delivery Dashboard dialogs and the full gate

Local runs are on the WSL2 host (Ubuntu on Windows, kernel `6.6.87.2-microsoft-standard-WSL2`), from the
job worktree on branch `factory/474-cr-222-ui-deliveries`. The Windows logs come from native Windows
(`Microsoft Windows NT 10.0.26300.0`, node `v24.15.0`) via `powershell.exe -NoProfile -NonInteractive`.
Nothing opened a window on the desktop. The gate itself ran only in WSL, as `tools/ui-fidelity/INSTALL.md`
requires. No core, PostgreSQL or container was used: the app-side `/v1/*` answers come from the gate's fixture.

The gate (`gate.log`, `report.md`, `failures.md`) and `ui-build.log` ran at `6067040d`, the last commit that
changes `tools/ui-fidelity/fidelity.config.json` (the Manual receipts `eval`); `app-check.log` ran at `362c5bc4`
on the same UI build, after its check labels were made to name each button. The UI test logs
(Linux and Windows), `windows-ui-build.log` and `ui-fidelity-test.log` ran at `faec143a`, the last commit that
changes `toolaah-ui/src`, `toolaah-ui/tests`, `tools/ui-fidelity/fixtures` or any `tools/ui-fidelity/*.mjs`; the
later commits change only the gate config's one `eval`, `toolaah-ui/README.md`, `tools/ui-fidelity/INSTALL.md`
and this folder. Each log names its commit in its first line.

| Log | Command | What it shows |
|---|---|---|
| `gate.log` | `node tools/ui-fidelity/fidelity.mjs <config> fidelity-out` from the repo root, with `toolaah-ui/dist` (`npm ci && npm run build`) served by `npx vite preview --port 5140 --strictPort` and no core | The gate runs all 490 cases (70 states x 7 breakpoints): `PASS: 490/490 cases pass`, `exit code: 0`. Run time: `real 18m36.174s`. |
| `report.md` | verbatim copy of `fidelity-out/report.md` from that run | 490 case rows, all `PASS`, 0 `**FAIL**`. "Token mismatches: None." and "Axe serious/critical (app): None." Every case has a 0 px diff except `page-overview/*/focus-nav` (597-605 px, 0.038%-0.096%, under the unchanged 0.1% limit; the focus ring on the active nav button, as in CR-220 and CR-221). |
| `failures.md` | `python3 evidence/CR-222/failures.py evidence/CR-222/report.md evidence/CR-222/failures.md` | "Failing cases: none." The script exits 1 on any `**FAIL**` row or a row count other than 490; it exited 0. |
| `ui-test.log` | `cd toolaah-ui && npm test -- --reporter=verbose` (Linux) | 60 files, 574 tests pass, each listed by name, including the new `tests/{stock,received_due,activity_history,settings_page}` files, `tests/deliveries/{deliveries,flow}.test.tsx`, `tests/overview/overview.test.tsx` and `src/App.test.tsx`. |
| `ui-build.log` | `cd toolaah-ui && npm run build` (Linux) | `vite build` succeeds. |
| `windows-ui-test.log` | `cd toolaah-ui && npm test -- --reporter=verbose` (Windows) | 60 files, 574 tests pass, each listed by name. |
| `windows-ui-build.log` | `cd toolaah-ui && npm run build` (Windows) | `vite build` succeeds. |
| `ui-fidelity-test.log` | `cd tools/ui-fidelity && npm test` (Linux) | 6 pass. No `tools/ui-fidelity/*.mjs` file changed in this job (only `fidelity.config.json`, `fixtures/v1.json` and `INSTALL.md`), so no gate test was added. |
| `app-check.log` | `node evidence/CR-222/app-check.cjs http://localhost:5140/` (built app, gate fixture and clock, real mouse and keyboard in Chromium) | All 11 nav buttons render a screen, none "Not built yet". Stock "Reserve for DL-2041", then the shortfall decision, then Documents and "Issue demo DO & pro forma" leave Stock's button disabled. Confirm receipt with an empty reference toasts "Choose a received bar and provide a matched confirmation reference."; with a reference it confirms. Settings "Create demo API key", then Close, leaves Create disabled and Revoke enabled. There is no `input[type=password]`, nothing is stored, every `/v1` request is a GET and every other request is a same-origin GET for the app files. |
| `checks.log` | `bash /mnt/c/toolaah/factory/checks.sh` from the job worktree | The full factory checks: `toolaah checks passed`, exit 0. The first committed copy came from a clean clone of the branch at `5a428f94` (no untracked files), because the job worktree's run reads this folder's committed logs, `checks.log` included; the current copy is the job worktree's own run, with that log committed. |

For the Windows run, `git archive faec143a toolaah-ui contracts` was unpacked to
`C:\toolaah-wt\474-cr-222-ui-deliveries-winrun` (the UI tests read `contracts/` fixtures), `npm ci` was run there,
the logs were captured with `NO_COLOR=1` and UTF-8 console output, and then the folder was removed.

**Gate config for the local run.** `<config>` is `tools/ui-fidelity/fidelity.config.json` with two changes:
`appBase` is `http://localhost:5140` (the job port), and `appFixture` is an absolute path, because the copy lived
outside the folder. Nothing else differs. `git diff origin/main -- tools/ui-fidelity/fidelity.config.json` shows
only the one added `prototypeActions` entry (the Manual receipts removal below) and its note, and
`git diff origin/main -- .github/workflows` is empty.

## Gate timings
- Local full run (WSL2, 16 logical CPUs): `real 18m36.174s` for 490 cases at `6067040d` (`gate.log`); an earlier
  full run at `faec143a` (the first form of the Manual receipts `eval`) took `real 18m55.716s`, also 490/490. Both
  are down from 62m38s in CR-221, because no case waits 30 s on a missing selector any more.
- CI `ui-fidelity` on PR #1031 at `d1003f7b` (same UI code as `faec143a`; run 53268260696): job 17m14s
  (07:48:34 to 08:05:48 UTC), of which the "Run UI fidelity gate" step took 16m28s; inside the 30-minute job
  limit. Its uploaded `ui-fidelity-report` artifact has 490 `PASS` rows, 0 `**FAIL**`, "Token mismatches: None."
  and "Axe serious/critical (app): None." No timeout or Playwright default was changed.

## Manual receipts paragraph removed on both sides (ADR-052, 2027-01-02)
Payments are outside v1 (`01-brd.md` §4). Following the Lakshmana ruling of ADR-052 (2027-01-02), the app's
Overview no longer renders "Manual receipts: …" and its parser no longer reads `manual_receipts_paise`. The gate's
config-level `prototypeActions` gain one `eval`, right after the `#login` removal, that removes only that
paragraph from the prototype's Daily desk panel; it is a no-op when the paragraph is absent. It affects the 28
`page-overview` cases and the 14 `dialogs/new-booking*` cases (the Overview sits behind the modal there). It is
not a mask, and no threshold, mask, breakpoint, token selector, state or action changed. It claims no separate
Dipen approval. See `tools/ui-fidelity/INSTALL.md`, "Manual receipts paragraph omitted".

## Reported to Lakshmana (Assumptions 2-4)
These states show features that v1 leaves out. They are kept exactly as the prototype shows them, read from
the UI-defined fields in `toolaah-ui/README.md` or the session flags, and reported here and in the PR rather than
dropped or changed. Every submit in them only changes in-memory UI state and/or shows the prototype's toast;
nothing is sent. Each state is named as `screen / breakpoints / state` (all 7 breakpoints: desktop, laptop,
tablet-l, tablet, phone-l, mobile, mobile-s).
- **API keys (Assumption 2).** v1 has no API keys or login, and the contract has no key endpoint. The prototype
  labels these "design preview" and shows the fixed `DEMO-ONLY-KEY-NOT-VALID`; no credential is generated,
  stored or sent.
  - `dialogs / all 7 breakpoints / api-key-created`
  - `error-and-after-action / all 7 breakpoints / settings-key-created-closed`
  - `error-and-after-action / all 7 breakpoints / settings-revoke-dialog`
  - the "API credentials" and "Access and recovery" panels in `page-settings / all 7 breakpoints / default`,
    `page-settings / all 7 breakpoints / hover-primary`, `page-settings / all 7 breakpoints / hover-nav` and
    `page-settings / all 7 breakpoints / focus-nav`
- **Received & Due (Assumption 3).** Manual customer receipts and supplier payments; payment/credit is outside v1
  (`01-brd.md` §4). "Save manual entry" only toasts.
  - `page-received-and-due / all 7 breakpoints / default`
  - `page-received-and-due / all 7 breakpoints / hover-primary`
  - `page-received-and-due / all 7 breakpoints / hover-nav`
  - `page-received-and-due / all 7 breakpoints / focus-nav`
- **The shortfall approval and its chains (Assumption 4).** The Documents dialog's "Known payment shortfall …
  Approval required" step, and the recorded shortfall decision that gates "Issue demo DO & pro forma":
  - `dialogs / all 7 breakpoints / documents`
  - `error-and-after-action / all 7 breakpoints / shortfall-decision-recorded`
  - `error-and-after-action / all 7 breakpoints / documents-issue-enabled`
  - `error-and-after-action / all 7 breakpoints / documents-issued`
  - `error-and-after-action / all 7 breakpoints / stock-disabled-after-issue`
  - `error-and-after-action / all 7 breakpoints / receipt-dialog-enabled`
  - `error-and-after-action / all 7 breakpoints / receipt-missing-ref-toast`
- **The Tally invoice cancellation step (Assumption 4).** "Accountant confirms cancellation of existing Tally
  invoice" in Cancel documents (SCR-19), an accounting flow outside v1:
  - `error-and-after-action / all 7 breakpoints / cancel-dialog`
  - `error-and-after-action / all 7 breakpoints / cancel-no-reason-toast`
- **Non-persisting actions (Assumption 1).** Reserve, the shortfall decision, Issue, Confirm receipt,
  cancellation and the API key actions change only the in-memory session flags; none is wired to
  `POST /v1/allotments/*`, `/v1/dos`, `/v1/receipts` or `/v1/deliveries`. Whether that is acceptable for v1 is for
  the approver.
- **The new read item kinds are UI-defined.** `stock_bar`, `business_settings`, `supplier_receipt`, `money_entry`,
  `audit` and the delivery's `bar_ref` are open-object items on `GET /v1/status`, `/v1/pending` and `/v1/events`
  that core does not serve yet (`toolaah-ui/README.md`). Until it does, the live Stock, Received & Due and
  Activity history list nothing and Settings shows its result-shape alert.

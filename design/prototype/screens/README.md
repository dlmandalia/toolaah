> Historical interaction demo predating finalQ&A. Use ../00-SOURCE-AND-DECISIONS.md and ../design/emerald-reference/BUSINESS-PRECEDENCE.md. Old paymentapproval/partialshortage/gatedcarry behavior below is superseded and is not production authority.

# Clickable screen demonstration

Open `index.html` directly in any modern browser; no server or installation required. Enter the demo workspace with the prefilled fictional login. Do not enter real credentials or customer data. All data are illustrative, in memory only, and reset on refresh. The source includes no external resources, communications calls or live backend.

This is a responsive interpretation of recovered reference images `../references/original-mockups/asset-5.png` through `asset-11.png`. It retains their seven primary operational tabs, gold cream/silver blue styling, green active tab, expanded booking detail and delivery actions. Supporting screens add login/recovery, stock, settlement, contacts, business activity history and API key settings. See `../03-SCREEN-SPECIFICATION.md` for all 23 production screen contracts and missing production behavior.

## Review path

1. Enter demo; review Overview and Today.
2. Open Silver Ledger and expand Select delivery; Gold Ledger uses separate gold rate units.
3. Open Deliveries → Allocate bars → reserve bar 000471.
4. Return to Deliveries → Settle weight; vary priced quantity between 0 and 1kg and see the draft projection.
5. Record an explicit release decision for the illustrative known payment shortfall, with a reason; open Documents and issue demo DO/pro forma. Allocated bar becomes frozen.
6. Open Activity history for business audit events. Receipt confirmation requires an explicit goods-received statement and source reference through the UI or API.
7. Confirm the illustrative received bar and see nominal confirmed quantity change. Refresh to reset.
8. Review Stock supplier receipt, Received & Due, Contacts and Settings. Create an illustrative API key; its nonworking value appears once. Close the dialog, inspect metadata, then revoke it.

Account recovery is deployment-administrator assisted and adds no mail provider. Carried-weight application remains preview-only pending the business eligibility decision. Document issue is a demo simplification: the production app must issue DO then pro forma as separately recoverable steps. Import, file selection, contact/settings edits and navigation filters are visual examples rather than persisted operations. The date input illustrates date selection; its demo records do not change. Supplier receipt illustrates the opposite obligation direction but does not post. No documents are actually generated. This API-first product has matching business actions in UI and authenticated API; the offline demonstration implements neither an API nor real authentication. External client communication is outside the product.

## Verification

All seven original primary mockups were visually inspected as source references. Inline JavaScript syntax and render generation were checked with Node. Run `node screens/smoke-check.cjs` from the package folder to repeat 11 navigation renders and 12 dialog generation checks using a mock DOM, plus confirmed-receipt cancellation and key display guards.

The API-first revision was rechecked in a real browser: demo login, illustrative API key creation and revocation, Activity history, and all 11 navigation destinations at 320/768/1440px without whole-page overflow. Refreshed visual evidence and scope are recorded in `../quality/BROWSER-VERIFICATION.md`. Full native validation, focus handling, keyboard/screen-reader accessibility and production behaviour require implementation testing. This prototype is design input, not implemented application software.

QA updates: confirmed receipts disable cancellation and stock release, with handler guards. Weight pricing requires a positive rate when priced quantity is positive. Recovery token/new-password preview, warning-only UNKNOWN payment, optional late weight treatment, and supplier partial-price quantity/rate preview are included. API credentials demonstrate one-time display and revocation with a visibly invalid value; they cannot authenticate. No live credentials or postings occur.

## Version 1.2 scope

The revised BRD/PRD and screen specification govern original-booking history, supplier requested portions, nominal-only receipts, later physical reconciliation, dated opening/correction movements and later pricing of existing carry. This offline mock demonstrates the bar-linked receipt path and illustrative settlement controls; it does not implement the new nominal-only reconciliation, supplier request persistence, opening-balance posting or carry-pricing APIs. Treatment may remain Not chosen at receipt; an unknown payment requires no separate acknowledgment. The known-shortfall decision remains explicit. Physical use of prior carry is still a gated preview; later pricing of existing carry is a separate supported production requirement.

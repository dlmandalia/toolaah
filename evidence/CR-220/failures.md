# CR-220 failures: every FAIL in report.md, mapped to #1020 or #1021

Source: `report.md` in this folder (490 rows: 28 PASS, 462 FAIL). `page-overview`: 28/28 PASS. Unmapped failures: 0. #1020: 210 cases. #1021: 252 cases.

Mapping uses the lists in the Lakshmana ruling on #1017 (ADR-052 addendum, 2027-01-01): `page-*` screens map with all their states; `dialogs` and `error-and-after-action` map by state name. Generated from `report.md` by `map-failures.py` (this folder): `python3 evidence/CR-220/map-failures.py evidence/CR-220/report.md evidence/CR-220/failures.md`.

| case | issue | screen / state in the ruling | why it fails (report note) |
|---|---|---|---|
| page-today__desktop__default | #1020 | `page-today` / `default` | 100.000% (size 1440x1130 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-today__desktop__hover-primary | #1020 | `page-today` / `hover-primary` | action error: 100.000% (error: app click #nav button:text-is("Today"): locator.click: Timeout 30000ms exceeded.) |
| page-today__desktop__hover-nav | #1020 | `page-today` / `hover-nav` | 100.000% (size 1440x1130 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-today__desktop__focus-nav | #1020 | `page-today` / `focus-nav` | 100.000% (size 1440x1130 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-gold-ledger__desktop__default | #1020 | `page-gold-ledger` / `default` | 100.000% (size 1440x1120 vs 1440x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__desktop__hover-primary | #1020 | `page-gold-ledger` / `hover-primary` | 100.000% (size 1440x1120 vs 1440x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__desktop__hover-nav | #1020 | `page-gold-ledger` / `hover-nav` | 100.000% (size 1440x1120 vs 1440x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__desktop__focus-nav | #1020 | `page-gold-ledger` / `focus-nav` | 100.000% (size 1440x1120 vs 1440x900), 5 token mismatches, 0 axe fails |
| page-silver-ledger__desktop__default | #1020 | `page-silver-ledger` / `default` | 100.000% (size 1440x1250 vs 1440x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__desktop__hover-primary | #1020 | `page-silver-ledger` / `hover-primary` | 100.000% (size 1440x1250 vs 1440x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__desktop__hover-nav | #1020 | `page-silver-ledger` / `hover-nav` | 100.000% (size 1440x1250 vs 1440x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__desktop__focus-nav | #1020 | `page-silver-ledger` / `focus-nav` | 100.000% (size 1440x1250 vs 1440x900), 14 token mismatches, 0 axe fails |
| page-reference-rate-pending__desktop__default | #1020 | `page-reference-rate-pending` / `default` | 100.000% (size 1440x942 vs 1440x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__desktop__hover-primary | #1020 | `page-reference-rate-pending` / `hover-primary` | 100.000% (size 1440x942 vs 1440x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__desktop__hover-nav | #1020 | `page-reference-rate-pending` / `hover-nav` | 100.000% (size 1440x942 vs 1440x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__desktop__focus-nav | #1020 | `page-reference-rate-pending` / `focus-nav` | 100.000% (size 1440x942 vs 1440x900), 8 token mismatches, 0 axe fails |
| page-deliveries__desktop__default | #1021 | `page-deliveries` / `default` | 100.000% (size 1440x1110 vs 1440x900), 13 token mismatches, 0 axe fails |
| page-deliveries__desktop__hover-primary | #1021 | `page-deliveries` / `hover-primary` | 100.000% (size 1440x1110 vs 1440x900), 13 token mismatches, 0 axe fails |
| page-deliveries__desktop__hover-nav | #1021 | `page-deliveries` / `hover-nav` | 100.000% (size 1440x1110 vs 1440x900), 13 token mismatches, 0 axe fails |
| page-deliveries__desktop__focus-nav | #1021 | `page-deliveries` / `focus-nav` | 100.000% (size 1440x1110 vs 1440x900), 13 token mismatches, 0 axe fails |
| page-received-and-due__desktop__default | #1021 | `page-received-and-due` / `default` | 100.000% (size 1440x1109 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__desktop__hover-primary | #1021 | `page-received-and-due` / `hover-primary` | 100.000% (size 1440x1109 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__desktop__hover-nav | #1021 | `page-received-and-due` / `hover-nav` | 100.000% (size 1440x1109 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__desktop__focus-nav | #1021 | `page-received-and-due` / `focus-nav` | 100.000% (size 1440x1109 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-stock__desktop__default | #1021 | `page-stock` / `default` | 100.000% (size 1440x1163 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-stock__desktop__hover-primary | #1021 | `page-stock` / `hover-primary` | 100.000% (size 1440x1163 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-stock__desktop__hover-nav | #1021 | `page-stock` / `hover-nav` | 100.000% (size 1440x1163 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-stock__desktop__focus-nav | #1021 | `page-stock` / `focus-nav` | 100.000% (size 1440x1163 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-contacts__desktop__default | #1020 | `page-contacts` / `default` | 100.000% (size 1440x1116 vs 1440x900), 7 token mismatches, 0 axe fails |
| page-contacts__desktop__hover-primary | #1020 | `page-contacts` / `hover-primary` | 100.000% (size 1440x1116 vs 1440x900), 7 token mismatches, 0 axe fails |
| page-contacts__desktop__hover-nav | #1020 | `page-contacts` / `hover-nav` | 100.000% (size 1440x1116 vs 1440x900), 7 token mismatches, 0 axe fails |
| page-contacts__desktop__focus-nav | #1020 | `page-contacts` / `focus-nav` | 100.000% (size 1440x1116 vs 1440x900), 7 token mismatches, 0 axe fails |
| page-activity-history__desktop__default | #1021 | `page-activity-history` / `default` | 100.000% (size 1440x1048 vs 1440x900), 4 token mismatches, 0 axe fails |
| page-activity-history__desktop__hover-primary | #1021 | `page-activity-history` / `hover-primary` | 100.000% (size 1440x1048 vs 1440x900), 4 token mismatches, 0 axe fails |
| page-activity-history__desktop__hover-nav | #1021 | `page-activity-history` / `hover-nav` | 100.000% (size 1440x1048 vs 1440x900), 4 token mismatches, 0 axe fails |
| page-activity-history__desktop__focus-nav | #1021 | `page-activity-history` / `focus-nav` | 100.000% (size 1440x1048 vs 1440x900), 4 token mismatches, 0 axe fails |
| page-settings__desktop__default | #1021 | `page-settings` / `default` | 100.000% (size 1440x1520 vs 1440x900), 8 token mismatches, 0 axe fails |
| page-settings__desktop__hover-primary | #1021 | `page-settings` / `hover-primary` | 100.000% (size 1440x1520 vs 1440x900), 8 token mismatches, 0 axe fails |
| page-settings__desktop__hover-nav | #1021 | `page-settings` / `hover-nav` | 100.000% (size 1440x1520 vs 1440x900), 8 token mismatches, 0 axe fails |
| page-settings__desktop__focus-nav | #1021 | `page-settings` / `focus-nav` | 100.000% (size 1440x1520 vs 1440x900), 8 token mismatches, 0 axe fails |
| dialogs__desktop__new-booking | #1020 | `dialogs` / `new-booking` | 47.435% (762989 px), 15 token mismatches, 0 axe fails |
| dialogs__desktop__new-booking-focus-field | #1020 | `dialogs` / `new-booking-focus-field` | action error: 100.000% (error: app focus dialog input[type=number]: locator.focus: Timeout 30000ms exceeded.) |
| dialogs__desktop__gold-select-inline | #1020 | `dialogs` / `gold-select-inline` | action error: 100.000% (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__desktop__gold-select-dialog-source | #1020 | `dialogs` / `gold-select-dialog-source` | action error: 100.000% (error: app click #content button:text-is("Edit / create gold booking"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__desktop__silver-select-inline | #1020 | `dialogs` / `silver-select-inline` | action error: 100.000% (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__desktop__weight-history | #1020 | `dialogs` / `weight-history` | action error: 100.000% (error: app click #content button:text-is("Weight history & apply carried weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__desktop__settle-weight | #1020 | `dialogs` / `settle-weight` | action error: 100.000% (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__desktop__settle-weight-focus | #1020 | `dialogs` / `settle-weight-focus` | action error: 100.000% (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__desktop__payment-shortfall | #1020 | `dialogs` / `payment-shortfall` | action error: 100.000% (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__desktop__documents | #1021 | `dialogs` / `documents` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__desktop__confirm-receipt | #1021 | `dialogs` / `confirm-receipt` | action error: 100.000% (error: app click #content button:text-is("Confirm receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__desktop__supplier-receipt | #1021 | `dialogs` / `supplier-receipt` | action error: 100.000% (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__desktop__api-key-created | #1021 | `dialogs` / `api-key-created` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__shortfall-decision-recorded | #1021 | `error-and-after-action` / `shortfall-decision-recorded` | action error: 100.000% (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__documents-issue-enabled | #1021 | `error-and-after-action` / `documents-issue-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__documents-issued | #1021 | `error-and-after-action` / `documents-issued` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__stock-disabled-after-issue | #1021 | `error-and-after-action` / `stock-disabled-after-issue` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__receipt-dialog-enabled | #1021 | `error-and-after-action` / `receipt-dialog-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__receipt-missing-ref-toast | #1021 | `error-and-after-action` / `receipt-missing-ref-toast` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__cancel-dialog | #1021 | `error-and-after-action` / `cancel-dialog` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__cancel-no-reason-toast | #1021 | `error-and-after-action` / `cancel-no-reason-toast` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__stock-reserved | #1021 | `error-and-after-action` / `stock-reserved` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__stock-review-toast | #1021 | `error-and-after-action` / `stock-review-toast` | action error: 100.000% (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__contacts-add-toast | #1020 | `error-and-after-action` / `contacts-add-toast` | action error: 100.000% (error: app click #content button:text-is("Add company or contact"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__settings-key-created-closed | #1021 | `error-and-after-action` / `settings-key-created-closed` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__settings-revoke-dialog | #1021 | `error-and-after-action` / `settings-revoke-dialog` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| page-today__laptop__default | #1020 | `page-today` / `default` | 100.000% (size 1280x1130 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-today__laptop__hover-primary | #1020 | `page-today` / `hover-primary` | 100.000% (size 1280x1130 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-today__laptop__hover-nav | #1020 | `page-today` / `hover-nav` | 100.000% (size 1280x1130 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-today__laptop__focus-nav | #1020 | `page-today` / `focus-nav` | 100.000% (size 1280x1130 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-gold-ledger__laptop__default | #1020 | `page-gold-ledger` / `default` | 100.000% (size 1280x1120 vs 1280x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__laptop__hover-primary | #1020 | `page-gold-ledger` / `hover-primary` | 100.000% (size 1280x1120 vs 1280x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__laptop__hover-nav | #1020 | `page-gold-ledger` / `hover-nav` | 100.000% (size 1280x1120 vs 1280x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__laptop__focus-nav | #1020 | `page-gold-ledger` / `focus-nav` | 100.000% (size 1280x1120 vs 1280x900), 5 token mismatches, 0 axe fails |
| page-silver-ledger__laptop__default | #1020 | `page-silver-ledger` / `default` | 100.000% (size 1280x1250 vs 1280x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__laptop__hover-primary | #1020 | `page-silver-ledger` / `hover-primary` | 100.000% (size 1280x1250 vs 1280x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__laptop__hover-nav | #1020 | `page-silver-ledger` / `hover-nav` | 100.000% (size 1280x1250 vs 1280x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__laptop__focus-nav | #1020 | `page-silver-ledger` / `focus-nav` | 100.000% (size 1280x1250 vs 1280x900), 14 token mismatches, 0 axe fails |
| page-reference-rate-pending__laptop__default | #1020 | `page-reference-rate-pending` / `default` | 100.000% (size 1280x942 vs 1280x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__laptop__hover-primary | #1020 | `page-reference-rate-pending` / `hover-primary` | 100.000% (size 1280x942 vs 1280x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__laptop__hover-nav | #1020 | `page-reference-rate-pending` / `hover-nav` | 100.000% (size 1280x942 vs 1280x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__laptop__focus-nav | #1020 | `page-reference-rate-pending` / `focus-nav` | 100.000% (size 1280x942 vs 1280x900), 8 token mismatches, 0 axe fails |
| page-deliveries__laptop__default | #1021 | `page-deliveries` / `default` | 100.000% (size 1280x1110 vs 1280x900), 13 token mismatches, 0 axe fails |
| page-deliveries__laptop__hover-primary | #1021 | `page-deliveries` / `hover-primary` | 100.000% (size 1280x1110 vs 1280x900), 13 token mismatches, 0 axe fails |
| page-deliveries__laptop__hover-nav | #1021 | `page-deliveries` / `hover-nav` | 100.000% (size 1280x1110 vs 1280x900), 13 token mismatches, 0 axe fails |
| page-deliveries__laptop__focus-nav | #1021 | `page-deliveries` / `focus-nav` | 100.000% (size 1280x1110 vs 1280x900), 13 token mismatches, 0 axe fails |
| page-received-and-due__laptop__default | #1021 | `page-received-and-due` / `default` | 100.000% (size 1280x1109 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__laptop__hover-primary | #1021 | `page-received-and-due` / `hover-primary` | 100.000% (size 1280x1109 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__laptop__hover-nav | #1021 | `page-received-and-due` / `hover-nav` | 100.000% (size 1280x1109 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__laptop__focus-nav | #1021 | `page-received-and-due` / `focus-nav` | 100.000% (size 1280x1109 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-stock__laptop__default | #1021 | `page-stock` / `default` | 100.000% (size 1280x1182 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-stock__laptop__hover-primary | #1021 | `page-stock` / `hover-primary` | 100.000% (size 1280x1182 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-stock__laptop__hover-nav | #1021 | `page-stock` / `hover-nav` | 100.000% (size 1280x1182 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-stock__laptop__focus-nav | #1021 | `page-stock` / `focus-nav` | 100.000% (size 1280x1182 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-contacts__laptop__default | #1020 | `page-contacts` / `default` | 100.000% (size 1280x1116 vs 1280x900), 7 token mismatches, 0 axe fails |
| page-contacts__laptop__hover-primary | #1020 | `page-contacts` / `hover-primary` | 100.000% (size 1280x1116 vs 1280x900), 7 token mismatches, 0 axe fails |
| page-contacts__laptop__hover-nav | #1020 | `page-contacts` / `hover-nav` | 100.000% (size 1280x1116 vs 1280x900), 7 token mismatches, 0 axe fails |
| page-contacts__laptop__focus-nav | #1020 | `page-contacts` / `focus-nav` | 100.000% (size 1280x1116 vs 1280x900), 7 token mismatches, 0 axe fails |
| page-activity-history__laptop__default | #1021 | `page-activity-history` / `default` | 100.000% (size 1280x1048 vs 1280x900), 4 token mismatches, 0 axe fails |
| page-activity-history__laptop__hover-primary | #1021 | `page-activity-history` / `hover-primary` | 100.000% (size 1280x1048 vs 1280x900), 4 token mismatches, 0 axe fails |
| page-activity-history__laptop__hover-nav | #1021 | `page-activity-history` / `hover-nav` | 100.000% (size 1280x1048 vs 1280x900), 4 token mismatches, 0 axe fails |
| page-activity-history__laptop__focus-nav | #1021 | `page-activity-history` / `focus-nav` | 100.000% (size 1280x1048 vs 1280x900), 4 token mismatches, 0 axe fails |
| page-settings__laptop__default | #1021 | `page-settings` / `default` | 100.000% (size 1280x1540 vs 1280x900), 8 token mismatches, 0 axe fails |
| page-settings__laptop__hover-primary | #1021 | `page-settings` / `hover-primary` | 100.000% (size 1280x1540 vs 1280x900), 8 token mismatches, 0 axe fails |
| page-settings__laptop__hover-nav | #1021 | `page-settings` / `hover-nav` | 100.000% (size 1280x1540 vs 1280x900), 8 token mismatches, 0 axe fails |
| page-settings__laptop__focus-nav | #1021 | `page-settings` / `focus-nav` | 100.000% (size 1280x1540 vs 1280x900), 8 token mismatches, 0 axe fails |
| dialogs__laptop__new-booking | #1020 | `dialogs` / `new-booking` | 43.522% (622265 px), 15 token mismatches, 0 axe fails |
| dialogs__laptop__new-booking-focus-field | #1020 | `dialogs` / `new-booking-focus-field` | action error: 100.000% (error: app focus dialog input[type=number]: locator.focus: Timeout 30000ms exceeded.) |
| dialogs__laptop__gold-select-inline | #1020 | `dialogs` / `gold-select-inline` | action error: 100.000% (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__laptop__gold-select-dialog-source | #1020 | `dialogs` / `gold-select-dialog-source` | action error: 100.000% (error: app click #content button:text-is("Edit / create gold booking"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__laptop__silver-select-inline | #1020 | `dialogs` / `silver-select-inline` | action error: 100.000% (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__laptop__weight-history | #1020 | `dialogs` / `weight-history` | action error: 100.000% (error: app click #content button:text-is("Weight history & apply carried weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__laptop__settle-weight | #1020 | `dialogs` / `settle-weight` | action error: 100.000% (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__laptop__settle-weight-focus | #1020 | `dialogs` / `settle-weight-focus` | action error: 100.000% (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__laptop__payment-shortfall | #1020 | `dialogs` / `payment-shortfall` | action error: 100.000% (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__laptop__documents | #1021 | `dialogs` / `documents` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__laptop__confirm-receipt | #1021 | `dialogs` / `confirm-receipt` | action error: 100.000% (error: app click #content button:text-is("Confirm receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__laptop__supplier-receipt | #1021 | `dialogs` / `supplier-receipt` | action error: 100.000% (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__laptop__api-key-created | #1021 | `dialogs` / `api-key-created` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__shortfall-decision-recorded | #1021 | `error-and-after-action` / `shortfall-decision-recorded` | action error: 100.000% (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__documents-issue-enabled | #1021 | `error-and-after-action` / `documents-issue-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__documents-issued | #1021 | `error-and-after-action` / `documents-issued` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__stock-disabled-after-issue | #1021 | `error-and-after-action` / `stock-disabled-after-issue` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__receipt-dialog-enabled | #1021 | `error-and-after-action` / `receipt-dialog-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__receipt-missing-ref-toast | #1021 | `error-and-after-action` / `receipt-missing-ref-toast` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__cancel-dialog | #1021 | `error-and-after-action` / `cancel-dialog` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__cancel-no-reason-toast | #1021 | `error-and-after-action` / `cancel-no-reason-toast` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__stock-reserved | #1021 | `error-and-after-action` / `stock-reserved` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__stock-review-toast | #1021 | `error-and-after-action` / `stock-review-toast` | action error: 100.000% (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__contacts-add-toast | #1020 | `error-and-after-action` / `contacts-add-toast` | action error: 100.000% (error: app click #content button:text-is("Add company or contact"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__settings-key-created-closed | #1021 | `error-and-after-action` / `settings-key-created-closed` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__settings-revoke-dialog | #1021 | `error-and-after-action` / `settings-revoke-dialog` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| page-today__tablet-l__default | #1020 | `page-today` / `default` | 100.000% (size 900x1122 vs 900x900), 10 token mismatches, 0 axe fails |
| page-today__tablet-l__hover-primary | #1020 | `page-today` / `hover-primary` | 100.000% (size 900x1122 vs 900x900), 10 token mismatches, 0 axe fails |
| page-today__tablet-l__hover-nav | #1020 | `page-today` / `hover-nav` | 100.000% (size 900x1122 vs 900x900), 10 token mismatches, 0 axe fails |
| page-today__tablet-l__focus-nav | #1020 | `page-today` / `focus-nav` | 100.000% (size 900x1122 vs 900x900), 10 token mismatches, 0 axe fails |
| page-gold-ledger__tablet-l__default | #1020 | `page-gold-ledger` / `default` | 100.000% (size 900x1189 vs 900x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__tablet-l__hover-primary | #1020 | `page-gold-ledger` / `hover-primary` | 100.000% (size 900x1189 vs 900x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__tablet-l__hover-nav | #1020 | `page-gold-ledger` / `hover-nav` | 100.000% (size 900x1189 vs 900x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__tablet-l__focus-nav | #1020 | `page-gold-ledger` / `focus-nav` | 100.000% (size 900x1189 vs 900x900), 5 token mismatches, 0 axe fails |
| page-silver-ledger__tablet-l__default | #1020 | `page-silver-ledger` / `default` | 100.000% (size 900x1319 vs 900x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__tablet-l__hover-primary | #1020 | `page-silver-ledger` / `hover-primary` | 100.000% (size 900x1319 vs 900x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__tablet-l__hover-nav | #1020 | `page-silver-ledger` / `hover-nav` | 100.000% (size 900x1319 vs 900x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__tablet-l__focus-nav | #1020 | `page-silver-ledger` / `focus-nav` | 100.000% (size 900x1319 vs 900x900), 14 token mismatches, 0 axe fails |
| page-reference-rate-pending__tablet-l__default | #1020 | `page-reference-rate-pending` / `default` | 100.000% (size 900x934 vs 900x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__tablet-l__hover-primary | #1020 | `page-reference-rate-pending` / `hover-primary` | 100.000% (size 900x934 vs 900x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__tablet-l__hover-nav | #1020 | `page-reference-rate-pending` / `hover-nav` | 100.000% (size 900x934 vs 900x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__tablet-l__focus-nav | #1020 | `page-reference-rate-pending` / `focus-nav` | 100.000% (size 900x934 vs 900x900), 8 token mismatches, 0 axe fails |
| page-deliveries__tablet-l__default | #1021 | `page-deliveries` / `default` | 100.000% (size 900x1273 vs 900x900), 13 token mismatches, 0 axe fails |
| page-deliveries__tablet-l__hover-primary | #1021 | `page-deliveries` / `hover-primary` | 100.000% (size 900x1273 vs 900x900), 13 token mismatches, 0 axe fails |
| page-deliveries__tablet-l__hover-nav | #1021 | `page-deliveries` / `hover-nav` | 100.000% (size 900x1273 vs 900x900), 13 token mismatches, 0 axe fails |
| page-deliveries__tablet-l__focus-nav | #1021 | `page-deliveries` / `focus-nav` | 100.000% (size 900x1273 vs 900x900), 13 token mismatches, 0 axe fails |
| page-received-and-due__tablet-l__default | #1021 | `page-received-and-due` / `default` | 100.000% (size 900x1474 vs 900x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__tablet-l__hover-primary | #1021 | `page-received-and-due` / `hover-primary` | 100.000% (size 900x1474 vs 900x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__tablet-l__hover-nav | #1021 | `page-received-and-due` / `hover-nav` | 100.000% (size 900x1474 vs 900x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__tablet-l__focus-nav | #1021 | `page-received-and-due` / `focus-nav` | 100.000% (size 900x1474 vs 900x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet-l__default | #1021 | `page-stock` / `default` | 100.000% (size 900x1460 vs 900x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet-l__hover-primary | #1021 | `page-stock` / `hover-primary` | 100.000% (size 900x1460 vs 900x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet-l__hover-nav | #1021 | `page-stock` / `hover-nav` | 100.000% (size 900x1460 vs 900x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet-l__focus-nav | #1021 | `page-stock` / `focus-nav` | 100.000% (size 900x1460 vs 900x900), 10 token mismatches, 0 axe fails |
| page-contacts__tablet-l__default | #1020 | `page-contacts` / `default` | 100.000% (size 900x1108 vs 900x900), 7 token mismatches, 0 axe fails |
| page-contacts__tablet-l__hover-primary | #1020 | `page-contacts` / `hover-primary` | 100.000% (size 900x1108 vs 900x900), 7 token mismatches, 0 axe fails |
| page-contacts__tablet-l__hover-nav | #1020 | `page-contacts` / `hover-nav` | 100.000% (size 900x1108 vs 900x900), 7 token mismatches, 0 axe fails |
| page-contacts__tablet-l__focus-nav | #1020 | `page-contacts` / `focus-nav` | 100.000% (size 900x1108 vs 900x900), 7 token mismatches, 0 axe fails |
| page-activity-history__tablet-l__default | #1021 | `page-activity-history` / `default` | 100.000% (size 900x1060 vs 900x900), 4 token mismatches, 0 axe fails |
| page-activity-history__tablet-l__hover-primary | #1021 | `page-activity-history` / `hover-primary` | 100.000% (size 900x1060 vs 900x900), 4 token mismatches, 0 axe fails |
| page-activity-history__tablet-l__hover-nav | #1021 | `page-activity-history` / `hover-nav` | 100.000% (size 900x1060 vs 900x900), 4 token mismatches, 0 axe fails |
| page-activity-history__tablet-l__focus-nav | #1021 | `page-activity-history` / `focus-nav` | 100.000% (size 900x1060 vs 900x900), 4 token mismatches, 0 axe fails |
| page-settings__tablet-l__default | #1021 | `page-settings` / `default` | 100.000% (size 900x1554 vs 900x900), 8 token mismatches, 0 axe fails |
| page-settings__tablet-l__hover-primary | #1021 | `page-settings` / `hover-primary` | 100.000% (size 900x1554 vs 900x900), 8 token mismatches, 0 axe fails |
| page-settings__tablet-l__hover-nav | #1021 | `page-settings` / `hover-nav` | 100.000% (size 900x1554 vs 900x900), 8 token mismatches, 0 axe fails |
| page-settings__tablet-l__focus-nav | #1021 | `page-settings` / `focus-nav` | 100.000% (size 900x1554 vs 900x900), 8 token mismatches, 0 axe fails |
| dialogs__tablet-l__new-booking | #1020 | `dialogs` / `new-booking` | 20.676% (301276 px), 15 token mismatches, 0 axe fails |
| dialogs__tablet-l__new-booking-focus-field | #1020 | `dialogs` / `new-booking-focus-field` | action error: 100.000% (error: app focus dialog input[type=number]: locator.focus: Timeout 30000ms exceeded.) |
| dialogs__tablet-l__gold-select-inline | #1020 | `dialogs` / `gold-select-inline` | action error: 100.000% (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet-l__gold-select-dialog-source | #1020 | `dialogs` / `gold-select-dialog-source` | action error: 100.000% (error: app click #content button:text-is("Edit / create gold booking"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet-l__silver-select-inline | #1020 | `dialogs` / `silver-select-inline` | action error: 100.000% (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet-l__weight-history | #1020 | `dialogs` / `weight-history` | action error: 100.000% (error: app click #content button:text-is("Weight history & apply carried weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet-l__settle-weight | #1020 | `dialogs` / `settle-weight` | action error: 100.000% (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet-l__settle-weight-focus | #1020 | `dialogs` / `settle-weight-focus` | action error: 100.000% (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet-l__payment-shortfall | #1020 | `dialogs` / `payment-shortfall` | action error: 100.000% (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet-l__documents | #1021 | `dialogs` / `documents` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet-l__confirm-receipt | #1021 | `dialogs` / `confirm-receipt` | action error: 100.000% (error: app click #content button:text-is("Confirm receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet-l__supplier-receipt | #1021 | `dialogs` / `supplier-receipt` | action error: 100.000% (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet-l__api-key-created | #1021 | `dialogs` / `api-key-created` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__shortfall-decision-recorded | #1021 | `error-and-after-action` / `shortfall-decision-recorded` | action error: 100.000% (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__documents-issue-enabled | #1021 | `error-and-after-action` / `documents-issue-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__documents-issued | #1021 | `error-and-after-action` / `documents-issued` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__stock-disabled-after-issue | #1021 | `error-and-after-action` / `stock-disabled-after-issue` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__receipt-dialog-enabled | #1021 | `error-and-after-action` / `receipt-dialog-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__receipt-missing-ref-toast | #1021 | `error-and-after-action` / `receipt-missing-ref-toast` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__cancel-dialog | #1021 | `error-and-after-action` / `cancel-dialog` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__cancel-no-reason-toast | #1021 | `error-and-after-action` / `cancel-no-reason-toast` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__stock-reserved | #1021 | `error-and-after-action` / `stock-reserved` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__stock-review-toast | #1021 | `error-and-after-action` / `stock-review-toast` | action error: 100.000% (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__contacts-add-toast | #1020 | `error-and-after-action` / `contacts-add-toast` | action error: 100.000% (error: app click #content button:text-is("Add company or contact"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__settings-key-created-closed | #1021 | `error-and-after-action` / `settings-key-created-closed` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__settings-revoke-dialog | #1021 | `error-and-after-action` / `settings-revoke-dialog` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| page-today__tablet__default | #1020 | `page-today` / `default` | 100.000% (size 768x1170 vs 768x900), 10 token mismatches, 0 axe fails |
| page-today__tablet__hover-primary | #1020 | `page-today` / `hover-primary` | 100.000% (size 768x1170 vs 768x900), 10 token mismatches, 0 axe fails |
| page-today__tablet__hover-nav | #1020 | `page-today` / `hover-nav` | 100.000% (size 768x1170 vs 768x900), 10 token mismatches, 0 axe fails |
| page-today__tablet__focus-nav | #1020 | `page-today` / `focus-nav` | 100.000% (size 768x1170 vs 768x900), 10 token mismatches, 0 axe fails |
| page-gold-ledger__tablet__default | #1020 | `page-gold-ledger` / `default` | 100.000% (size 768x1260 vs 768x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__tablet__hover-primary | #1020 | `page-gold-ledger` / `hover-primary` | 100.000% (size 768x1260 vs 768x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__tablet__hover-nav | #1020 | `page-gold-ledger` / `hover-nav` | 100.000% (size 768x1260 vs 768x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__tablet__focus-nav | #1020 | `page-gold-ledger` / `focus-nav` | 100.000% (size 768x1260 vs 768x900), 5 token mismatches, 0 axe fails |
| page-silver-ledger__tablet__default | #1020 | `page-silver-ledger` / `default` | 100.000% (size 768x1367 vs 768x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__tablet__hover-primary | #1020 | `page-silver-ledger` / `hover-primary` | 100.000% (size 768x1367 vs 768x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__tablet__hover-nav | #1020 | `page-silver-ledger` / `hover-nav` | 100.000% (size 768x1367 vs 768x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__tablet__focus-nav | #1020 | `page-silver-ledger` / `focus-nav` | 100.000% (size 768x1367 vs 768x900), 14 token mismatches, 0 axe fails |
| page-reference-rate-pending__tablet__default | #1020 | `page-reference-rate-pending` / `default` | 100.000% (size 768x1005 vs 768x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__tablet__hover-primary | #1020 | `page-reference-rate-pending` / `hover-primary` | 100.000% (size 768x1005 vs 768x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__tablet__hover-nav | #1020 | `page-reference-rate-pending` / `hover-nav` | 100.000% (size 768x1005 vs 768x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__tablet__focus-nav | #1020 | `page-reference-rate-pending` / `focus-nav` | 100.000% (size 768x1005 vs 768x900), 8 token mismatches, 0 axe fails |
| page-deliveries__tablet__default | #1021 | `page-deliveries` / `default` | 100.000% (size 768x1321 vs 768x900), 13 token mismatches, 0 axe fails |
| page-deliveries__tablet__hover-primary | #1021 | `page-deliveries` / `hover-primary` | 100.000% (size 768x1321 vs 768x900), 13 token mismatches, 0 axe fails |
| page-deliveries__tablet__hover-nav | #1021 | `page-deliveries` / `hover-nav` | 100.000% (size 768x1321 vs 768x900), 13 token mismatches, 0 axe fails |
| page-deliveries__tablet__focus-nav | #1021 | `page-deliveries` / `focus-nav` | 100.000% (size 768x1321 vs 768x900), 13 token mismatches, 0 axe fails |
| page-received-and-due__tablet__default | #1021 | `page-received-and-due` / `default` | 100.000% (size 768x1544 vs 768x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__tablet__hover-primary | #1021 | `page-received-and-due` / `hover-primary` | 100.000% (size 768x1544 vs 768x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__tablet__hover-nav | #1021 | `page-received-and-due` / `hover-nav` | 100.000% (size 768x1544 vs 768x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__tablet__focus-nav | #1021 | `page-received-and-due` / `focus-nav` | 100.000% (size 768x1544 vs 768x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet__default | #1021 | `page-stock` / `default` | 100.000% (size 768x1528 vs 768x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet__hover-primary | #1021 | `page-stock` / `hover-primary` | 100.000% (size 768x1528 vs 768x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet__hover-nav | #1021 | `page-stock` / `hover-nav` | 100.000% (size 768x1528 vs 768x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet__focus-nav | #1021 | `page-stock` / `focus-nav` | 100.000% (size 768x1528 vs 768x900), 10 token mismatches, 0 axe fails |
| page-contacts__tablet__default | #1020 | `page-contacts` / `default` | 100.000% (size 768x1156 vs 768x900), 7 token mismatches, 0 axe fails |
| page-contacts__tablet__hover-primary | #1020 | `page-contacts` / `hover-primary` | 100.000% (size 768x1156 vs 768x900), 7 token mismatches, 0 axe fails |
| page-contacts__tablet__hover-nav | #1020 | `page-contacts` / `hover-nav` | 100.000% (size 768x1156 vs 768x900), 7 token mismatches, 0 axe fails |
| page-contacts__tablet__focus-nav | #1020 | `page-contacts` / `focus-nav` | 100.000% (size 768x1156 vs 768x900), 7 token mismatches, 0 axe fails |
| page-activity-history__tablet__default | #1021 | `page-activity-history` / `default` | 100.000% (size 768x1108 vs 768x900), 4 token mismatches, 0 axe fails |
| page-activity-history__tablet__hover-primary | #1021 | `page-activity-history` / `hover-primary` | 100.000% (size 768x1108 vs 768x900), 4 token mismatches, 0 axe fails |
| page-activity-history__tablet__hover-nav | #1021 | `page-activity-history` / `hover-nav` | 100.000% (size 768x1108 vs 768x900), 4 token mismatches, 0 axe fails |
| page-activity-history__tablet__focus-nav | #1021 | `page-activity-history` / `focus-nav` | 100.000% (size 768x1108 vs 768x900), 4 token mismatches, 0 axe fails |
| page-settings__tablet__default | #1021 | `page-settings` / `default` | 100.000% (size 768x1602 vs 768x900), 8 token mismatches, 0 axe fails |
| page-settings__tablet__hover-primary | #1021 | `page-settings` / `hover-primary` | 100.000% (size 768x1602 vs 768x900), 8 token mismatches, 0 axe fails |
| page-settings__tablet__hover-nav | #1021 | `page-settings` / `hover-nav` | 100.000% (size 768x1602 vs 768x900), 8 token mismatches, 0 axe fails |
| page-settings__tablet__focus-nav | #1021 | `page-settings` / `focus-nav` | 100.000% (size 768x1602 vs 768x900), 8 token mismatches, 0 axe fails |
| dialogs__tablet__new-booking | #1020 | `dialogs` / `new-booking` | 15.197% (194556 px), 15 token mismatches, 0 axe fails |
| dialogs__tablet__new-booking-focus-field | #1020 | `dialogs` / `new-booking-focus-field` | action error: 100.000% (error: app focus dialog input[type=number]: locator.focus: Timeout 30000ms exceeded.) |
| dialogs__tablet__gold-select-inline | #1020 | `dialogs` / `gold-select-inline` | action error: 100.000% (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet__gold-select-dialog-source | #1020 | `dialogs` / `gold-select-dialog-source` | action error: 100.000% (error: app click #content button:text-is("Edit / create gold booking"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet__silver-select-inline | #1020 | `dialogs` / `silver-select-inline` | action error: 100.000% (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet__weight-history | #1020 | `dialogs` / `weight-history` | action error: 100.000% (error: app click #content button:text-is("Weight history & apply carried weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet__settle-weight | #1020 | `dialogs` / `settle-weight` | action error: 100.000% (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet__settle-weight-focus | #1020 | `dialogs` / `settle-weight-focus` | action error: 100.000% (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet__payment-shortfall | #1020 | `dialogs` / `payment-shortfall` | action error: 100.000% (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet__documents | #1021 | `dialogs` / `documents` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet__confirm-receipt | #1021 | `dialogs` / `confirm-receipt` | action error: 100.000% (error: app click #content button:text-is("Confirm receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet__supplier-receipt | #1021 | `dialogs` / `supplier-receipt` | action error: 100.000% (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet__api-key-created | #1021 | `dialogs` / `api-key-created` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__shortfall-decision-recorded | #1021 | `error-and-after-action` / `shortfall-decision-recorded` | action error: 100.000% (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__documents-issue-enabled | #1021 | `error-and-after-action` / `documents-issue-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__documents-issued | #1021 | `error-and-after-action` / `documents-issued` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__stock-disabled-after-issue | #1021 | `error-and-after-action` / `stock-disabled-after-issue` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__receipt-dialog-enabled | #1021 | `error-and-after-action` / `receipt-dialog-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__receipt-missing-ref-toast | #1021 | `error-and-after-action` / `receipt-missing-ref-toast` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__cancel-dialog | #1021 | `error-and-after-action` / `cancel-dialog` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__cancel-no-reason-toast | #1021 | `error-and-after-action` / `cancel-no-reason-toast` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__stock-reserved | #1021 | `error-and-after-action` / `stock-reserved` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__stock-review-toast | #1021 | `error-and-after-action` / `stock-review-toast` | action error: 100.000% (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__contacts-add-toast | #1020 | `error-and-after-action` / `contacts-add-toast` | action error: 100.000% (error: app click #content button:text-is("Add company or contact"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__settings-key-created-closed | #1021 | `error-and-after-action` / `settings-key-created-closed` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__settings-revoke-dialog | #1021 | `error-and-after-action` / `settings-revoke-dialog` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| page-today__phone-l__default | #1020 | `page-today` / `default` | 100.000% (size 650x1034 vs 650x900), 10 token mismatches, 0 axe fails |
| page-today__phone-l__hover-primary | #1020 | `page-today` / `hover-primary` | 100.000% (size 650x1034 vs 650x900), 10 token mismatches, 0 axe fails |
| page-today__phone-l__hover-nav | #1020 | `page-today` / `hover-nav` | 100.000% (size 650x1034 vs 650x900), 10 token mismatches, 0 axe fails |
| page-today__phone-l__focus-nav | #1020 | `page-today` / `focus-nav` | 100.000% (size 650x1034 vs 650x900), 10 token mismatches, 0 axe fails |
| page-gold-ledger__phone-l__default | #1020 | `page-gold-ledger` / `default` | 100.000% (size 650x1207 vs 650x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__phone-l__hover-primary | #1020 | `page-gold-ledger` / `hover-primary` | 100.000% (size 650x1207 vs 650x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__phone-l__hover-nav | #1020 | `page-gold-ledger` / `hover-nav` | 100.000% (size 650x1207 vs 650x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__phone-l__focus-nav | #1020 | `page-gold-ledger` / `focus-nav` | 100.000% (size 650x1207 vs 650x900), 5 token mismatches, 0 axe fails |
| page-silver-ledger__phone-l__default | #1020 | `page-silver-ledger` / `default` | 100.000% (size 650x1479 vs 650x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__phone-l__hover-primary | #1020 | `page-silver-ledger` / `hover-primary` | 100.000% (size 650x1479 vs 650x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__phone-l__hover-nav | #1020 | `page-silver-ledger` / `hover-nav` | 100.000% (size 650x1479 vs 650x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__phone-l__focus-nav | #1020 | `page-silver-ledger` / `focus-nav` | 100.000% (size 650x1479 vs 650x900), 14 token mismatches, 0 axe fails |
| page-reference-rate-pending__phone-l__default | #1020 | `page-reference-rate-pending` / `default` | 100.000% (size 650x961 vs 650x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__phone-l__hover-primary | #1020 | `page-reference-rate-pending` / `hover-primary` | 100.000% (size 650x961 vs 650x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__phone-l__hover-nav | #1020 | `page-reference-rate-pending` / `hover-nav` | 100.000% (size 650x961 vs 650x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__phone-l__focus-nav | #1020 | `page-reference-rate-pending` / `focus-nav` | 100.000% (size 650x961 vs 650x900), 8 token mismatches, 0 axe fails |
| page-deliveries__phone-l__default | #1021 | `page-deliveries` / `default` | 100.000% (size 650x1261 vs 650x900), 13 token mismatches, 0 axe fails |
| page-deliveries__phone-l__hover-primary | #1021 | `page-deliveries` / `hover-primary` | 100.000% (size 650x1261 vs 650x900), 13 token mismatches, 0 axe fails |
| page-deliveries__phone-l__hover-nav | #1021 | `page-deliveries` / `hover-nav` | 100.000% (size 650x1261 vs 650x900), 13 token mismatches, 0 axe fails |
| page-deliveries__phone-l__focus-nav | #1021 | `page-deliveries` / `focus-nav` | 100.000% (size 650x1261 vs 650x900), 13 token mismatches, 0 axe fails |
| page-received-and-due__phone-l__default | #1021 | `page-received-and-due` / `default` | 100.000% (size 650x1599 vs 650x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__phone-l__hover-primary | #1021 | `page-received-and-due` / `hover-primary` | 100.000% (size 650x1599 vs 650x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__phone-l__hover-nav | #1021 | `page-received-and-due` / `hover-nav` | 100.000% (size 650x1599 vs 650x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__phone-l__focus-nav | #1021 | `page-received-and-due` / `focus-nav` | 100.000% (size 650x1599 vs 650x900), 10 token mismatches, 0 axe fails |
| page-stock__phone-l__default | #1021 | `page-stock` / `default` | 100.000% (size 650x1375 vs 650x900), 10 token mismatches, 0 axe fails |
| page-stock__phone-l__hover-primary | #1021 | `page-stock` / `hover-primary` | 100.000% (size 650x1375 vs 650x900), 10 token mismatches, 0 axe fails |
| page-stock__phone-l__hover-nav | #1021 | `page-stock` / `hover-nav` | 100.000% (size 650x1375 vs 650x900), 10 token mismatches, 0 axe fails |
| page-stock__phone-l__focus-nav | #1021 | `page-stock` / `focus-nav` | 100.000% (size 650x1375 vs 650x900), 10 token mismatches, 0 axe fails |
| page-contacts__phone-l__default | #1020 | `page-contacts` / `default` | 100.000% (size 650x1003 vs 650x900), 7 token mismatches, 0 axe fails |
| page-contacts__phone-l__hover-primary | #1020 | `page-contacts` / `hover-primary` | 100.000% (size 650x1003 vs 650x900), 7 token mismatches, 0 axe fails |
| page-contacts__phone-l__hover-nav | #1020 | `page-contacts` / `hover-nav` | 100.000% (size 650x1003 vs 650x900), 7 token mismatches, 0 axe fails |
| page-contacts__phone-l__focus-nav | #1020 | `page-contacts` / `focus-nav` | 100.000% (size 650x1003 vs 650x900), 7 token mismatches, 0 axe fails |
| page-activity-history__phone-l__default | #1021 | `page-activity-history` / `default` | 100.000% (size 650x971 vs 650x900), 4 token mismatches, 0 axe fails |
| page-activity-history__phone-l__hover-primary | #1021 | `page-activity-history` / `hover-primary` | 100.000% (size 650x971 vs 650x900), 4 token mismatches, 0 axe fails |
| page-activity-history__phone-l__hover-nav | #1021 | `page-activity-history` / `hover-nav` | 100.000% (size 650x971 vs 650x900), 4 token mismatches, 0 axe fails |
| page-activity-history__phone-l__focus-nav | #1021 | `page-activity-history` / `focus-nav` | 100.000% (size 650x971 vs 650x900), 4 token mismatches, 0 axe fails |
| page-settings__phone-l__default | #1021 | `page-settings` / `default` | 100.000% (size 650x1638 vs 650x900), 8 token mismatches, 0 axe fails |
| page-settings__phone-l__hover-primary | #1021 | `page-settings` / `hover-primary` | 100.000% (size 650x1638 vs 650x900), 8 token mismatches, 0 axe fails |
| page-settings__phone-l__hover-nav | #1021 | `page-settings` / `hover-nav` | 100.000% (size 650x1638 vs 650x900), 8 token mismatches, 0 axe fails |
| page-settings__phone-l__focus-nav | #1021 | `page-settings` / `focus-nav` | 100.000% (size 650x1638 vs 650x900), 8 token mismatches, 0 axe fails |
| dialogs__phone-l__new-booking | #1020 | `dialogs` / `new-booking` | 11.829% (125715 px), 15 token mismatches, 0 axe fails |
| dialogs__phone-l__new-booking-focus-field | #1020 | `dialogs` / `new-booking-focus-field` | action error: 100.000% (error: app focus dialog input[type=number]: locator.focus: Timeout 30000ms exceeded.) |
| dialogs__phone-l__gold-select-inline | #1020 | `dialogs` / `gold-select-inline` | action error: 100.000% (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__phone-l__gold-select-dialog-source | #1020 | `dialogs` / `gold-select-dialog-source` | action error: 100.000% (error: app click #content button:text-is("Edit / create gold booking"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__phone-l__silver-select-inline | #1020 | `dialogs` / `silver-select-inline` | action error: 100.000% (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__phone-l__weight-history | #1020 | `dialogs` / `weight-history` | action error: 100.000% (error: app click #content button:text-is("Weight history & apply carried weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__phone-l__settle-weight | #1020 | `dialogs` / `settle-weight` | action error: 100.000% (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__phone-l__settle-weight-focus | #1020 | `dialogs` / `settle-weight-focus` | action error: 100.000% (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__phone-l__payment-shortfall | #1020 | `dialogs` / `payment-shortfall` | action error: 100.000% (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__phone-l__documents | #1021 | `dialogs` / `documents` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__phone-l__confirm-receipt | #1021 | `dialogs` / `confirm-receipt` | action error: 100.000% (error: app click #content button:text-is("Confirm receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__phone-l__supplier-receipt | #1021 | `dialogs` / `supplier-receipt` | action error: 100.000% (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__phone-l__api-key-created | #1021 | `dialogs` / `api-key-created` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__shortfall-decision-recorded | #1021 | `error-and-after-action` / `shortfall-decision-recorded` | action error: 100.000% (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__documents-issue-enabled | #1021 | `error-and-after-action` / `documents-issue-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__documents-issued | #1021 | `error-and-after-action` / `documents-issued` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__stock-disabled-after-issue | #1021 | `error-and-after-action` / `stock-disabled-after-issue` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__receipt-dialog-enabled | #1021 | `error-and-after-action` / `receipt-dialog-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__receipt-missing-ref-toast | #1021 | `error-and-after-action` / `receipt-missing-ref-toast` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__cancel-dialog | #1021 | `error-and-after-action` / `cancel-dialog` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__cancel-no-reason-toast | #1021 | `error-and-after-action` / `cancel-no-reason-toast` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__stock-reserved | #1021 | `error-and-after-action` / `stock-reserved` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__stock-review-toast | #1021 | `error-and-after-action` / `stock-review-toast` | action error: 100.000% (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__contacts-add-toast | #1020 | `error-and-after-action` / `contacts-add-toast` | action error: 100.000% (error: app click #content button:text-is("Add company or contact"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__settings-key-created-closed | #1021 | `error-and-after-action` / `settings-key-created-closed` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__settings-revoke-dialog | #1021 | `error-and-after-action` / `settings-revoke-dialog` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| page-today__mobile__default | #1020 | `page-today` / `default` | 100.000% (size 390x1239 vs 390x900), 11 token mismatches, 0 axe fails |
| page-today__mobile__hover-primary | #1020 | `page-today` / `hover-primary` | 100.000% (size 390x1239 vs 390x900), 11 token mismatches, 0 axe fails |
| page-today__mobile__hover-nav | #1020 | `page-today` / `hover-nav` | 100.000% (size 390x1239 vs 390x900), 11 token mismatches, 0 axe fails |
| page-today__mobile__focus-nav | #1020 | `page-today` / `focus-nav` | 100.000% (size 390x1239 vs 390x900), 11 token mismatches, 0 axe fails |
| page-gold-ledger__mobile__default | #1020 | `page-gold-ledger` / `default` | 100.000% (size 390x1436 vs 390x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__mobile__hover-primary | #1020 | `page-gold-ledger` / `hover-primary` | 100.000% (size 390x1436 vs 390x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__mobile__hover-nav | #1020 | `page-gold-ledger` / `hover-nav` | 100.000% (size 390x1436 vs 390x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__mobile__focus-nav | #1020 | `page-gold-ledger` / `focus-nav` | 100.000% (size 390x1436 vs 390x900), 5 token mismatches, 0 axe fails |
| page-silver-ledger__mobile__default | #1020 | `page-silver-ledger` / `default` | 100.000% (size 390x1773 vs 390x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__mobile__hover-primary | #1020 | `page-silver-ledger` / `hover-primary` | 100.000% (size 390x1773 vs 390x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__mobile__hover-nav | #1020 | `page-silver-ledger` / `hover-nav` | 100.000% (size 390x1773 vs 390x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__mobile__focus-nav | #1020 | `page-silver-ledger` / `focus-nav` | 100.000% (size 390x1773 vs 390x900), 14 token mismatches, 0 axe fails |
| page-reference-rate-pending__mobile__default | #1020 | `page-reference-rate-pending` / `default` | 100.000% (size 390x1146 vs 390x900), 9 token mismatches, 0 axe fails |
| page-reference-rate-pending__mobile__hover-primary | #1020 | `page-reference-rate-pending` / `hover-primary` | 100.000% (size 390x1146 vs 390x900), 9 token mismatches, 0 axe fails |
| page-reference-rate-pending__mobile__hover-nav | #1020 | `page-reference-rate-pending` / `hover-nav` | 100.000% (size 390x1146 vs 390x900), 9 token mismatches, 0 axe fails |
| page-reference-rate-pending__mobile__focus-nav | #1020 | `page-reference-rate-pending` / `focus-nav` | 100.000% (size 390x1146 vs 390x900), 9 token mismatches, 0 axe fails |
| page-deliveries__mobile__default | #1021 | `page-deliveries` / `default` | 100.000% (size 390x1588 vs 390x900), 13 token mismatches, 0 axe fails |
| page-deliveries__mobile__hover-primary | #1021 | `page-deliveries` / `hover-primary` | 100.000% (size 390x1588 vs 390x900), 13 token mismatches, 0 axe fails |
| page-deliveries__mobile__hover-nav | #1021 | `page-deliveries` / `hover-nav` | 100.000% (size 390x1588 vs 390x900), 13 token mismatches, 0 axe fails |
| page-deliveries__mobile__focus-nav | #1021 | `page-deliveries` / `focus-nav` | 100.000% (size 390x1588 vs 390x900), 13 token mismatches, 0 axe fails |
| page-received-and-due__mobile__default | #1021 | `page-received-and-due` / `default` | 100.000% (size 390x1701 vs 390x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__mobile__hover-primary | #1021 | `page-received-and-due` / `hover-primary` | 100.000% (size 390x1701 vs 390x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__mobile__hover-nav | #1021 | `page-received-and-due` / `hover-nav` | 100.000% (size 390x1701 vs 390x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__mobile__focus-nav | #1021 | `page-received-and-due` / `focus-nav` | 100.000% (size 390x1701 vs 390x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile__default | #1021 | `page-stock` / `default` | 100.000% (size 390x1710 vs 390x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile__hover-primary | #1021 | `page-stock` / `hover-primary` | 100.000% (size 390x1710 vs 390x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile__hover-nav | #1021 | `page-stock` / `hover-nav` | 100.000% (size 390x1710 vs 390x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile__focus-nav | #1021 | `page-stock` / `focus-nav` | 100.000% (size 390x1710 vs 390x900), 10 token mismatches, 0 axe fails |
| page-contacts__mobile__default | #1020 | `page-contacts` / `default` | 100.000% (size 390x1190 vs 390x900), 7 token mismatches, 0 axe fails |
| page-contacts__mobile__hover-primary | #1020 | `page-contacts` / `hover-primary` | 100.000% (size 390x1190 vs 390x900), 7 token mismatches, 0 axe fails |
| page-contacts__mobile__hover-nav | #1020 | `page-contacts` / `hover-nav` | 100.000% (size 390x1190 vs 390x900), 7 token mismatches, 0 axe fails |
| page-contacts__mobile__focus-nav | #1020 | `page-contacts` / `focus-nav` | 100.000% (size 390x1190 vs 390x900), 7 token mismatches, 0 axe fails |
| page-activity-history__mobile__default | #1021 | `page-activity-history` / `default` | 100.000% (size 390x1138 vs 390x900), 4 token mismatches, 0 axe fails |
| page-activity-history__mobile__hover-primary | #1021 | `page-activity-history` / `hover-primary` | 100.000% (size 390x1138 vs 390x900), 4 token mismatches, 0 axe fails |
| page-activity-history__mobile__hover-nav | #1021 | `page-activity-history` / `hover-nav` | 100.000% (size 390x1138 vs 390x900), 4 token mismatches, 0 axe fails |
| page-activity-history__mobile__focus-nav | #1021 | `page-activity-history` / `focus-nav` | 100.000% (size 390x1138 vs 390x900), 4 token mismatches, 0 axe fails |
| page-settings__mobile__default | #1021 | `page-settings` / `default` | 100.000% (size 390x1946 vs 390x900), 8 token mismatches, 0 axe fails |
| page-settings__mobile__hover-primary | #1021 | `page-settings` / `hover-primary` | 100.000% (size 390x1946 vs 390x900), 8 token mismatches, 0 axe fails |
| page-settings__mobile__hover-nav | #1021 | `page-settings` / `hover-nav` | 100.000% (size 390x1946 vs 390x900), 8 token mismatches, 0 axe fails |
| page-settings__mobile__focus-nav | #1021 | `page-settings` / `focus-nav` | 100.000% (size 390x1946 vs 390x900), 8 token mismatches, 0 axe fails |
| dialogs__mobile__new-booking | #1020 | `dialogs` / `new-booking` | 12.702% (93875 px), 15 token mismatches, 0 axe fails |
| dialogs__mobile__new-booking-focus-field | #1020 | `dialogs` / `new-booking-focus-field` | action error: 100.000% (error: app focus dialog input[type=number]: locator.focus: Timeout 30000ms exceeded.) |
| dialogs__mobile__gold-select-inline | #1020 | `dialogs` / `gold-select-inline` | action error: 100.000% (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile__gold-select-dialog-source | #1020 | `dialogs` / `gold-select-dialog-source` | action error: 100.000% (error: app click #content button:text-is("Edit / create gold booking"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile__silver-select-inline | #1020 | `dialogs` / `silver-select-inline` | action error: 100.000% (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile__weight-history | #1020 | `dialogs` / `weight-history` | action error: 100.000% (error: app click #content button:text-is("Weight history & apply carried weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile__settle-weight | #1020 | `dialogs` / `settle-weight` | action error: 100.000% (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile__settle-weight-focus | #1020 | `dialogs` / `settle-weight-focus` | action error: 100.000% (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile__payment-shortfall | #1020 | `dialogs` / `payment-shortfall` | action error: 100.000% (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile__documents | #1021 | `dialogs` / `documents` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile__confirm-receipt | #1021 | `dialogs` / `confirm-receipt` | action error: 100.000% (error: app click #content button:text-is("Confirm receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile__supplier-receipt | #1021 | `dialogs` / `supplier-receipt` | action error: 100.000% (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile__api-key-created | #1021 | `dialogs` / `api-key-created` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__shortfall-decision-recorded | #1021 | `error-and-after-action` / `shortfall-decision-recorded` | action error: 100.000% (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__documents-issue-enabled | #1021 | `error-and-after-action` / `documents-issue-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__documents-issued | #1021 | `error-and-after-action` / `documents-issued` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__stock-disabled-after-issue | #1021 | `error-and-after-action` / `stock-disabled-after-issue` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__receipt-dialog-enabled | #1021 | `error-and-after-action` / `receipt-dialog-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__receipt-missing-ref-toast | #1021 | `error-and-after-action` / `receipt-missing-ref-toast` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__cancel-dialog | #1021 | `error-and-after-action` / `cancel-dialog` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__cancel-no-reason-toast | #1021 | `error-and-after-action` / `cancel-no-reason-toast` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__stock-reserved | #1021 | `error-and-after-action` / `stock-reserved` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__stock-review-toast | #1021 | `error-and-after-action` / `stock-review-toast` | action error: 100.000% (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__contacts-add-toast | #1020 | `error-and-after-action` / `contacts-add-toast` | action error: 100.000% (error: app click #content button:text-is("Add company or contact"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__settings-key-created-closed | #1021 | `error-and-after-action` / `settings-key-created-closed` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__settings-revoke-dialog | #1021 | `error-and-after-action` / `settings-revoke-dialog` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| page-today__mobile-s__default | #1020 | `page-today` / `default` | 100.000% (size 320x1356 vs 320x900), 11 token mismatches, 0 axe fails |
| page-today__mobile-s__hover-primary | #1020 | `page-today` / `hover-primary` | 100.000% (size 320x1356 vs 320x900), 11 token mismatches, 0 axe fails |
| page-today__mobile-s__hover-nav | #1020 | `page-today` / `hover-nav` | 100.000% (size 320x1356 vs 320x900), 11 token mismatches, 0 axe fails |
| page-today__mobile-s__focus-nav | #1020 | `page-today` / `focus-nav` | 100.000% (size 320x1356 vs 320x900), 11 token mismatches, 0 axe fails |
| page-gold-ledger__mobile-s__default | #1020 | `page-gold-ledger` / `default` | 100.000% (size 320x1544 vs 320x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__mobile-s__hover-primary | #1020 | `page-gold-ledger` / `hover-primary` | 100.000% (size 320x1544 vs 320x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__mobile-s__hover-nav | #1020 | `page-gold-ledger` / `hover-nav` | 100.000% (size 320x1544 vs 320x900), 5 token mismatches, 0 axe fails |
| page-gold-ledger__mobile-s__focus-nav | #1020 | `page-gold-ledger` / `focus-nav` | 100.000% (size 320x1544 vs 320x900), 5 token mismatches, 0 axe fails |
| page-silver-ledger__mobile-s__default | #1020 | `page-silver-ledger` / `default` | 100.000% (size 320x1945 vs 320x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__mobile-s__hover-primary | #1020 | `page-silver-ledger` / `hover-primary` | 100.000% (size 320x1945 vs 320x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__mobile-s__hover-nav | #1020 | `page-silver-ledger` / `hover-nav` | 100.000% (size 320x1945 vs 320x900), 14 token mismatches, 0 axe fails |
| page-silver-ledger__mobile-s__focus-nav | #1020 | `page-silver-ledger` / `focus-nav` | 100.000% (size 320x1945 vs 320x900), 14 token mismatches, 0 axe fails |
| page-reference-rate-pending__mobile-s__default | #1020 | `page-reference-rate-pending` / `default` | 100.000% (size 320x1202 vs 320x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__mobile-s__hover-primary | #1020 | `page-reference-rate-pending` / `hover-primary` | 100.000% (size 320x1202 vs 320x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__mobile-s__hover-nav | #1020 | `page-reference-rate-pending` / `hover-nav` | 100.000% (size 320x1202 vs 320x900), 8 token mismatches, 0 axe fails |
| page-reference-rate-pending__mobile-s__focus-nav | #1020 | `page-reference-rate-pending` / `focus-nav` | 100.000% (size 320x1202 vs 320x900), 8 token mismatches, 0 axe fails |
| page-deliveries__mobile-s__default | #1021 | `page-deliveries` / `default` | 100.000% (size 320x1851 vs 320x900), 13 token mismatches, 0 axe fails |
| page-deliveries__mobile-s__hover-primary | #1021 | `page-deliveries` / `hover-primary` | 100.000% (size 320x1851 vs 320x900), 13 token mismatches, 0 axe fails |
| page-deliveries__mobile-s__hover-nav | #1021 | `page-deliveries` / `hover-nav` | 100.000% (size 320x1851 vs 320x900), 13 token mismatches, 0 axe fails |
| page-deliveries__mobile-s__focus-nav | #1021 | `page-deliveries` / `focus-nav` | 100.000% (size 320x1851 vs 320x900), 13 token mismatches, 0 axe fails |
| page-received-and-due__mobile-s__default | #1021 | `page-received-and-due` / `default` | 100.000% (size 320x1830 vs 320x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__mobile-s__hover-primary | #1021 | `page-received-and-due` / `hover-primary` | 100.000% (size 320x1830 vs 320x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__mobile-s__hover-nav | #1021 | `page-received-and-due` / `hover-nav` | 100.000% (size 320x1830 vs 320x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__mobile-s__focus-nav | #1021 | `page-received-and-due` / `focus-nav` | 100.000% (size 320x1830 vs 320x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile-s__default | #1021 | `page-stock` / `default` | 100.000% (size 320x1834 vs 320x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile-s__hover-primary | #1021 | `page-stock` / `hover-primary` | 100.000% (size 320x1834 vs 320x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile-s__hover-nav | #1021 | `page-stock` / `hover-nav` | 100.000% (size 320x1834 vs 320x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile-s__focus-nav | #1021 | `page-stock` / `focus-nav` | 100.000% (size 320x1834 vs 320x900), 10 token mismatches, 0 axe fails |
| page-contacts__mobile-s__default | #1020 | `page-contacts` / `default` | 100.000% (size 320x1351 vs 320x900), 7 token mismatches, 0 axe fails |
| page-contacts__mobile-s__hover-primary | #1020 | `page-contacts` / `hover-primary` | 100.000% (size 320x1351 vs 320x900), 7 token mismatches, 0 axe fails |
| page-contacts__mobile-s__hover-nav | #1020 | `page-contacts` / `hover-nav` | 100.000% (size 320x1351 vs 320x900), 7 token mismatches, 0 axe fails |
| page-contacts__mobile-s__focus-nav | #1020 | `page-contacts` / `focus-nav` | 100.000% (size 320x1351 vs 320x900), 7 token mismatches, 0 axe fails |
| page-activity-history__mobile-s__default | #1021 | `page-activity-history` / `default` | 100.000% (size 320x1319 vs 320x900), 5 token mismatches, 0 axe fails |
| page-activity-history__mobile-s__hover-primary | #1021 | `page-activity-history` / `hover-primary` | 100.000% (size 320x1319 vs 320x900), 5 token mismatches, 0 axe fails |
| page-activity-history__mobile-s__hover-nav | #1021 | `page-activity-history` / `hover-nav` | 100.000% (size 320x1319 vs 320x900), 5 token mismatches, 0 axe fails |
| page-activity-history__mobile-s__focus-nav | #1021 | `page-activity-history` / `focus-nav` | 100.000% (size 320x1319 vs 320x900), 5 token mismatches, 0 axe fails |
| page-settings__mobile-s__default | #1021 | `page-settings` / `default` | 100.000% (size 320x2115 vs 320x900), 8 token mismatches, 0 axe fails |
| page-settings__mobile-s__hover-primary | #1021 | `page-settings` / `hover-primary` | 100.000% (size 320x2115 vs 320x900), 8 token mismatches, 0 axe fails |
| page-settings__mobile-s__hover-nav | #1021 | `page-settings` / `hover-nav` | 100.000% (size 320x2115 vs 320x900), 8 token mismatches, 0 axe fails |
| page-settings__mobile-s__focus-nav | #1021 | `page-settings` / `focus-nav` | 100.000% (size 320x2115 vs 320x900), 8 token mismatches, 0 axe fails |
| dialogs__mobile-s__new-booking | #1020 | `dialogs` / `new-booking` | 13.426% (84769 px), 15 token mismatches, 0 axe fails |
| dialogs__mobile-s__new-booking-focus-field | #1020 | `dialogs` / `new-booking-focus-field` | action error: 100.000% (error: app focus dialog input[type=number]: locator.focus: Timeout 30000ms exceeded.) |
| dialogs__mobile-s__gold-select-inline | #1020 | `dialogs` / `gold-select-inline` | action error: 100.000% (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile-s__gold-select-dialog-source | #1020 | `dialogs` / `gold-select-dialog-source` | action error: 100.000% (error: app click #content button:text-is("Edit / create gold booking"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile-s__silver-select-inline | #1020 | `dialogs` / `silver-select-inline` | action error: 100.000% (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile-s__weight-history | #1020 | `dialogs` / `weight-history` | action error: 100.000% (error: app click #content button:text-is("Weight history & apply carried weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile-s__settle-weight | #1020 | `dialogs` / `settle-weight` | action error: 100.000% (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile-s__settle-weight-focus | #1020 | `dialogs` / `settle-weight-focus` | action error: 100.000% (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile-s__payment-shortfall | #1020 | `dialogs` / `payment-shortfall` | action error: 100.000% (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile-s__documents | #1021 | `dialogs` / `documents` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile-s__confirm-receipt | #1021 | `dialogs` / `confirm-receipt` | action error: 100.000% (error: app click #content button:text-is("Confirm receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile-s__supplier-receipt | #1021 | `dialogs` / `supplier-receipt` | action error: 100.000% (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile-s__api-key-created | #1021 | `dialogs` / `api-key-created` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__shortfall-decision-recorded | #1021 | `error-and-after-action` / `shortfall-decision-recorded` | action error: 100.000% (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__documents-issue-enabled | #1021 | `error-and-after-action` / `documents-issue-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__documents-issued | #1021 | `error-and-after-action` / `documents-issued` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__stock-disabled-after-issue | #1021 | `error-and-after-action` / `stock-disabled-after-issue` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__receipt-dialog-enabled | #1021 | `error-and-after-action` / `receipt-dialog-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__receipt-missing-ref-toast | #1021 | `error-and-after-action` / `receipt-missing-ref-toast` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__cancel-dialog | #1021 | `error-and-after-action` / `cancel-dialog` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__cancel-no-reason-toast | #1021 | `error-and-after-action` / `cancel-no-reason-toast` | action error: 100.000% (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__stock-reserved | #1021 | `error-and-after-action` / `stock-reserved` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__stock-review-toast | #1021 | `error-and-after-action` / `stock-review-toast` | action error: 100.000% (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__contacts-add-toast | #1020 | `error-and-after-action` / `contacts-add-toast` | action error: 100.000% (error: app click #content button:text-is("Add company or contact"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__settings-key-created-closed | #1021 | `error-and-after-action` / `settings-key-created-closed` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__settings-revoke-dialog | #1021 | `error-and-after-action` / `settings-revoke-dialog` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |

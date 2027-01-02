# CR-221 failures: every FAIL in report.md, mapped to the job that owns it

Source: `report.md` in this folder (490 rows of 490 configured cases: 266 PASS, 224 FAIL). `page-overview` (#1017): 28/28 PASS. #1020 (this job): 210/210 PASS. #1021 failures: 224. Blocking (a #1017 or #1020 case, or unmapped): 0. Missing case rows: 0.

Mapping uses the state lists in the Lakshmana ruling on #1017 (ADR-052 addendum, 2027-01-01): `page-*` screens map with all their states; `dialogs` and `error-and-after-action` map by state name. Generated from `report.md` by `map-failures.py` (this folder): `python3 evidence/CR-221/map-failures.py evidence/CR-221/report.md evidence/CR-221/failures.md`.

| case | issue | screen / state in the ruling | why it fails (report note) |
|---|---|---|---|
| page-received-and-due__desktop__default | #1021 | `page-received-and-due` / `default` | 100.000% (size 1440x1109 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__desktop__hover-primary | #1021 | `page-received-and-due` / `hover-primary` | 100.000% (size 1440x1109 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__desktop__hover-nav | #1021 | `page-received-and-due` / `hover-nav` | 100.000% (size 1440x1109 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__desktop__focus-nav | #1021 | `page-received-and-due` / `focus-nav` | 100.000% (size 1440x1109 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-stock__desktop__default | #1021 | `page-stock` / `default` | 100.000% (size 1440x1163 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-stock__desktop__hover-primary | #1021 | `page-stock` / `hover-primary` | 100.000% (size 1440x1163 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-stock__desktop__hover-nav | #1021 | `page-stock` / `hover-nav` | 100.000% (size 1440x1163 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-stock__desktop__focus-nav | #1021 | `page-stock` / `focus-nav` | 100.000% (size 1440x1163 vs 1440x900), 10 token mismatches, 0 axe fails |
| page-activity-history__desktop__default | #1021 | `page-activity-history` / `default` | 100.000% (size 1440x1048 vs 1440x900), 4 token mismatches, 0 axe fails |
| page-activity-history__desktop__hover-primary | #1021 | `page-activity-history` / `hover-primary` | 100.000% (size 1440x1048 vs 1440x900), 4 token mismatches, 0 axe fails |
| page-activity-history__desktop__hover-nav | #1021 | `page-activity-history` / `hover-nav` | 100.000% (size 1440x1048 vs 1440x900), 4 token mismatches, 0 axe fails |
| page-activity-history__desktop__focus-nav | #1021 | `page-activity-history` / `focus-nav` | 100.000% (size 1440x1048 vs 1440x900), 4 token mismatches, 0 axe fails |
| page-settings__desktop__default | #1021 | `page-settings` / `default` | 100.000% (size 1440x1520 vs 1440x900), 8 token mismatches, 0 axe fails |
| page-settings__desktop__hover-primary | #1021 | `page-settings` / `hover-primary` | 100.000% (size 1440x1520 vs 1440x900), 8 token mismatches, 0 axe fails |
| page-settings__desktop__hover-nav | #1021 | `page-settings` / `hover-nav` | 100.000% (size 1440x1520 vs 1440x900), 8 token mismatches, 0 axe fails |
| page-settings__desktop__focus-nav | #1021 | `page-settings` / `focus-nav` | 100.000% (size 1440x1520 vs 1440x900), 8 token mismatches, 0 axe fails |
| dialogs__desktop__documents | #1021 | `dialogs` / `documents` | 52.370% (837081 px), 14 token mismatches, 0 axe fails |
| dialogs__desktop__confirm-receipt | #1021 | `dialogs` / `confirm-receipt` | 60.598% (968592 px), 13 token mismatches, 0 axe fails |
| dialogs__desktop__supplier-receipt | #1021 | `dialogs` / `supplier-receipt` | action error: 100.000% (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__desktop__api-key-created | #1021 | `dialogs` / `api-key-created` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__shortfall-decision-recorded | #1021 | `error-and-after-action` / `shortfall-decision-recorded` | 0.076% (1219 px), 4 token mismatches, 0 axe fails |
| error-and-after-action__desktop__documents-issue-enabled | #1021 | `error-and-after-action` / `documents-issue-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__documents-issued | #1021 | `error-and-after-action` / `documents-issued` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__stock-disabled-after-issue | #1021 | `error-and-after-action` / `stock-disabled-after-issue` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__receipt-dialog-enabled | #1021 | `error-and-after-action` / `receipt-dialog-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__receipt-missing-ref-toast | #1021 | `error-and-after-action` / `receipt-missing-ref-toast` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__cancel-dialog | #1021 | `error-and-after-action` / `cancel-dialog` | action error: 100.000% (error: app click dialog button:text-is("Cancellation process"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__cancel-no-reason-toast | #1021 | `error-and-after-action` / `cancel-no-reason-toast` | action error: 100.000% (error: app click dialog button:text-is("Cancellation process"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__stock-reserved | #1021 | `error-and-after-action` / `stock-reserved` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__stock-review-toast | #1021 | `error-and-after-action` / `stock-review-toast` | action error: 100.000% (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__settings-key-created-closed | #1021 | `error-and-after-action` / `settings-key-created-closed` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__desktop__settings-revoke-dialog | #1021 | `error-and-after-action` / `settings-revoke-dialog` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| page-received-and-due__laptop__default | #1021 | `page-received-and-due` / `default` | 100.000% (size 1280x1109 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__laptop__hover-primary | #1021 | `page-received-and-due` / `hover-primary` | 100.000% (size 1280x1109 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__laptop__hover-nav | #1021 | `page-received-and-due` / `hover-nav` | 100.000% (size 1280x1109 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__laptop__focus-nav | #1021 | `page-received-and-due` / `focus-nav` | 100.000% (size 1280x1109 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-stock__laptop__default | #1021 | `page-stock` / `default` | 100.000% (size 1280x1182 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-stock__laptop__hover-primary | #1021 | `page-stock` / `hover-primary` | 100.000% (size 1280x1182 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-stock__laptop__hover-nav | #1021 | `page-stock` / `hover-nav` | 100.000% (size 1280x1182 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-stock__laptop__focus-nav | #1021 | `page-stock` / `focus-nav` | 100.000% (size 1280x1182 vs 1280x900), 10 token mismatches, 0 axe fails |
| page-activity-history__laptop__default | #1021 | `page-activity-history` / `default` | 100.000% (size 1280x1048 vs 1280x900), 4 token mismatches, 0 axe fails |
| page-activity-history__laptop__hover-primary | #1021 | `page-activity-history` / `hover-primary` | 100.000% (size 1280x1048 vs 1280x900), 4 token mismatches, 0 axe fails |
| page-activity-history__laptop__hover-nav | #1021 | `page-activity-history` / `hover-nav` | 100.000% (size 1280x1048 vs 1280x900), 4 token mismatches, 0 axe fails |
| page-activity-history__laptop__focus-nav | #1021 | `page-activity-history` / `focus-nav` | 100.000% (size 1280x1048 vs 1280x900), 4 token mismatches, 0 axe fails |
| page-settings__laptop__default | #1021 | `page-settings` / `default` | 100.000% (size 1280x1540 vs 1280x900), 8 token mismatches, 0 axe fails |
| page-settings__laptop__hover-primary | #1021 | `page-settings` / `hover-primary` | 100.000% (size 1280x1540 vs 1280x900), 8 token mismatches, 0 axe fails |
| page-settings__laptop__hover-nav | #1021 | `page-settings` / `hover-nav` | 100.000% (size 1280x1540 vs 1280x900), 8 token mismatches, 0 axe fails |
| page-settings__laptop__focus-nav | #1021 | `page-settings` / `focus-nav` | 100.000% (size 1280x1540 vs 1280x900), 8 token mismatches, 0 axe fails |
| dialogs__laptop__documents | #1021 | `dialogs` / `documents` | 48.928% (695174 px), 14 token mismatches, 0 axe fails |
| dialogs__laptop__confirm-receipt | #1021 | `dialogs` / `confirm-receipt` | 58.114% (825677 px), 13 token mismatches, 0 axe fails |
| dialogs__laptop__supplier-receipt | #1021 | `dialogs` / `supplier-receipt` | action error: 100.000% (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__laptop__api-key-created | #1021 | `dialogs` / `api-key-created` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__shortfall-decision-recorded | #1021 | `error-and-after-action` / `shortfall-decision-recorded` | 0.086% (1219 px), 4 token mismatches, 0 axe fails |
| error-and-after-action__laptop__documents-issue-enabled | #1021 | `error-and-after-action` / `documents-issue-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__documents-issued | #1021 | `error-and-after-action` / `documents-issued` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__stock-disabled-after-issue | #1021 | `error-and-after-action` / `stock-disabled-after-issue` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__receipt-dialog-enabled | #1021 | `error-and-after-action` / `receipt-dialog-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__receipt-missing-ref-toast | #1021 | `error-and-after-action` / `receipt-missing-ref-toast` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__cancel-dialog | #1021 | `error-and-after-action` / `cancel-dialog` | action error: 100.000% (error: app click dialog button:text-is("Cancellation process"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__cancel-no-reason-toast | #1021 | `error-and-after-action` / `cancel-no-reason-toast` | action error: 100.000% (error: app click dialog button:text-is("Cancellation process"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__stock-reserved | #1021 | `error-and-after-action` / `stock-reserved` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__stock-review-toast | #1021 | `error-and-after-action` / `stock-review-toast` | action error: 100.000% (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__settings-key-created-closed | #1021 | `error-and-after-action` / `settings-key-created-closed` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__laptop__settings-revoke-dialog | #1021 | `error-and-after-action` / `settings-revoke-dialog` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| page-received-and-due__tablet-l__default | #1021 | `page-received-and-due` / `default` | 100.000% (size 900x1474 vs 900x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__tablet-l__hover-primary | #1021 | `page-received-and-due` / `hover-primary` | 100.000% (size 900x1474 vs 900x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__tablet-l__hover-nav | #1021 | `page-received-and-due` / `hover-nav` | 100.000% (size 900x1474 vs 900x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__tablet-l__focus-nav | #1021 | `page-received-and-due` / `focus-nav` | 100.000% (size 900x1474 vs 900x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet-l__default | #1021 | `page-stock` / `default` | 100.000% (size 900x1460 vs 900x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet-l__hover-primary | #1021 | `page-stock` / `hover-primary` | 100.000% (size 900x1460 vs 900x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet-l__hover-nav | #1021 | `page-stock` / `hover-nav` | 100.000% (size 900x1460 vs 900x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet-l__focus-nav | #1021 | `page-stock` / `focus-nav` | 100.000% (size 900x1460 vs 900x900), 10 token mismatches, 0 axe fails |
| page-activity-history__tablet-l__default | #1021 | `page-activity-history` / `default` | 100.000% (size 900x1060 vs 900x900), 4 token mismatches, 0 axe fails |
| page-activity-history__tablet-l__hover-primary | #1021 | `page-activity-history` / `hover-primary` | 100.000% (size 900x1060 vs 900x900), 4 token mismatches, 0 axe fails |
| page-activity-history__tablet-l__hover-nav | #1021 | `page-activity-history` / `hover-nav` | 100.000% (size 900x1060 vs 900x900), 4 token mismatches, 0 axe fails |
| page-activity-history__tablet-l__focus-nav | #1021 | `page-activity-history` / `focus-nav` | 100.000% (size 900x1060 vs 900x900), 4 token mismatches, 0 axe fails |
| page-settings__tablet-l__default | #1021 | `page-settings` / `default` | 100.000% (size 900x1554 vs 900x900), 8 token mismatches, 0 axe fails |
| page-settings__tablet-l__hover-primary | #1021 | `page-settings` / `hover-primary` | 100.000% (size 900x1554 vs 900x900), 8 token mismatches, 0 axe fails |
| page-settings__tablet-l__hover-nav | #1021 | `page-settings` / `hover-nav` | 100.000% (size 900x1554 vs 900x900), 8 token mismatches, 0 axe fails |
| page-settings__tablet-l__focus-nav | #1021 | `page-settings` / `focus-nav` | 100.000% (size 900x1554 vs 900x900), 8 token mismatches, 0 axe fails |
| dialogs__tablet-l__documents | #1021 | `dialogs` / `documents` | 33.430% (383005 px), 14 token mismatches, 0 axe fails |
| dialogs__tablet-l__confirm-receipt | #1021 | `dialogs` / `confirm-receipt` | 44.761% (512824 px), 13 token mismatches, 0 axe fails |
| dialogs__tablet-l__supplier-receipt | #1021 | `dialogs` / `supplier-receipt` | action error: 100.000% (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet-l__api-key-created | #1021 | `dialogs` / `api-key-created` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__shortfall-decision-recorded | #1021 | `error-and-after-action` / `shortfall-decision-recorded` | 100.000% (size 900x1250 vs 900x1273), 10 token mismatches, 0 axe fails |
| error-and-after-action__tablet-l__documents-issue-enabled | #1021 | `error-and-after-action` / `documents-issue-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__documents-issued | #1021 | `error-and-after-action` / `documents-issued` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__stock-disabled-after-issue | #1021 | `error-and-after-action` / `stock-disabled-after-issue` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__receipt-dialog-enabled | #1021 | `error-and-after-action` / `receipt-dialog-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__receipt-missing-ref-toast | #1021 | `error-and-after-action` / `receipt-missing-ref-toast` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__cancel-dialog | #1021 | `error-and-after-action` / `cancel-dialog` | action error: 100.000% (error: app click dialog button:text-is("Cancellation process"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__cancel-no-reason-toast | #1021 | `error-and-after-action` / `cancel-no-reason-toast` | action error: 100.000% (error: app click dialog button:text-is("Cancellation process"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__stock-reserved | #1021 | `error-and-after-action` / `stock-reserved` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__stock-review-toast | #1021 | `error-and-after-action` / `stock-review-toast` | action error: 100.000% (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__settings-key-created-closed | #1021 | `error-and-after-action` / `settings-key-created-closed` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet-l__settings-revoke-dialog | #1021 | `error-and-after-action` / `settings-revoke-dialog` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| page-received-and-due__tablet__default | #1021 | `page-received-and-due` / `default` | 100.000% (size 768x1544 vs 768x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__tablet__hover-primary | #1021 | `page-received-and-due` / `hover-primary` | 100.000% (size 768x1544 vs 768x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__tablet__hover-nav | #1021 | `page-received-and-due` / `hover-nav` | 100.000% (size 768x1544 vs 768x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__tablet__focus-nav | #1021 | `page-received-and-due` / `focus-nav` | 100.000% (size 768x1544 vs 768x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet__default | #1021 | `page-stock` / `default` | 100.000% (size 768x1528 vs 768x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet__hover-primary | #1021 | `page-stock` / `hover-primary` | 100.000% (size 768x1528 vs 768x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet__hover-nav | #1021 | `page-stock` / `hover-nav` | 100.000% (size 768x1528 vs 768x900), 10 token mismatches, 0 axe fails |
| page-stock__tablet__focus-nav | #1021 | `page-stock` / `focus-nav` | 100.000% (size 768x1528 vs 768x900), 10 token mismatches, 0 axe fails |
| page-activity-history__tablet__default | #1021 | `page-activity-history` / `default` | 100.000% (size 768x1108 vs 768x900), 4 token mismatches, 0 axe fails |
| page-activity-history__tablet__hover-primary | #1021 | `page-activity-history` / `hover-primary` | 100.000% (size 768x1108 vs 768x900), 4 token mismatches, 0 axe fails |
| page-activity-history__tablet__hover-nav | #1021 | `page-activity-history` / `hover-nav` | 100.000% (size 768x1108 vs 768x900), 4 token mismatches, 0 axe fails |
| page-activity-history__tablet__focus-nav | #1021 | `page-activity-history` / `focus-nav` | 100.000% (size 768x1108 vs 768x900), 4 token mismatches, 0 axe fails |
| page-settings__tablet__default | #1021 | `page-settings` / `default` | 100.000% (size 768x1602 vs 768x900), 8 token mismatches, 0 axe fails |
| page-settings__tablet__hover-primary | #1021 | `page-settings` / `hover-primary` | 100.000% (size 768x1602 vs 768x900), 8 token mismatches, 0 axe fails |
| page-settings__tablet__hover-nav | #1021 | `page-settings` / `hover-nav` | 100.000% (size 768x1602 vs 768x900), 8 token mismatches, 0 axe fails |
| page-settings__tablet__focus-nav | #1021 | `page-settings` / `focus-nav` | 100.000% (size 768x1602 vs 768x900), 8 token mismatches, 0 axe fails |
| dialogs__tablet__documents | #1021 | `dialogs` / `documents` | 27.086% (274795 px), 14 token mismatches, 0 axe fails |
| dialogs__tablet__confirm-receipt | #1021 | `dialogs` / `confirm-receipt` | 39.481% (400550 px), 13 token mismatches, 0 axe fails |
| dialogs__tablet__supplier-receipt | #1021 | `dialogs` / `supplier-receipt` | action error: 100.000% (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__tablet__api-key-created | #1021 | `dialogs` / `api-key-created` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__shortfall-decision-recorded | #1021 | `error-and-after-action` / `shortfall-decision-recorded` | 0.116% (1179 px), 4 token mismatches, 0 axe fails |
| error-and-after-action__tablet__documents-issue-enabled | #1021 | `error-and-after-action` / `documents-issue-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__documents-issued | #1021 | `error-and-after-action` / `documents-issued` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__stock-disabled-after-issue | #1021 | `error-and-after-action` / `stock-disabled-after-issue` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__receipt-dialog-enabled | #1021 | `error-and-after-action` / `receipt-dialog-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__receipt-missing-ref-toast | #1021 | `error-and-after-action` / `receipt-missing-ref-toast` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__cancel-dialog | #1021 | `error-and-after-action` / `cancel-dialog` | action error: 100.000% (error: app click dialog button:text-is("Cancellation process"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__cancel-no-reason-toast | #1021 | `error-and-after-action` / `cancel-no-reason-toast` | action error: 100.000% (error: app click dialog button:text-is("Cancellation process"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__stock-reserved | #1021 | `error-and-after-action` / `stock-reserved` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__stock-review-toast | #1021 | `error-and-after-action` / `stock-review-toast` | action error: 100.000% (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__settings-key-created-closed | #1021 | `error-and-after-action` / `settings-key-created-closed` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__tablet__settings-revoke-dialog | #1021 | `error-and-after-action` / `settings-revoke-dialog` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| page-received-and-due__phone-l__default | #1021 | `page-received-and-due` / `default` | 100.000% (size 650x1599 vs 650x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__phone-l__hover-primary | #1021 | `page-received-and-due` / `hover-primary` | 100.000% (size 650x1599 vs 650x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__phone-l__hover-nav | #1021 | `page-received-and-due` / `hover-nav` | 100.000% (size 650x1599 vs 650x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__phone-l__focus-nav | #1021 | `page-received-and-due` / `focus-nav` | 100.000% (size 650x1599 vs 650x900), 10 token mismatches, 0 axe fails |
| page-stock__phone-l__default | #1021 | `page-stock` / `default` | 100.000% (size 650x1375 vs 650x900), 10 token mismatches, 0 axe fails |
| page-stock__phone-l__hover-primary | #1021 | `page-stock` / `hover-primary` | 100.000% (size 650x1375 vs 650x900), 10 token mismatches, 0 axe fails |
| page-stock__phone-l__hover-nav | #1021 | `page-stock` / `hover-nav` | 100.000% (size 650x1375 vs 650x900), 10 token mismatches, 0 axe fails |
| page-stock__phone-l__focus-nav | #1021 | `page-stock` / `focus-nav` | 100.000% (size 650x1375 vs 650x900), 10 token mismatches, 0 axe fails |
| page-activity-history__phone-l__default | #1021 | `page-activity-history` / `default` | 100.000% (size 650x971 vs 650x900), 4 token mismatches, 0 axe fails |
| page-activity-history__phone-l__hover-primary | #1021 | `page-activity-history` / `hover-primary` | 100.000% (size 650x971 vs 650x900), 4 token mismatches, 0 axe fails |
| page-activity-history__phone-l__hover-nav | #1021 | `page-activity-history` / `hover-nav` | 100.000% (size 650x971 vs 650x900), 4 token mismatches, 0 axe fails |
| page-activity-history__phone-l__focus-nav | #1021 | `page-activity-history` / `focus-nav` | 100.000% (size 650x971 vs 650x900), 4 token mismatches, 0 axe fails |
| page-settings__phone-l__default | #1021 | `page-settings` / `default` | 100.000% (size 650x1638 vs 650x900), 8 token mismatches, 0 axe fails |
| page-settings__phone-l__hover-primary | #1021 | `page-settings` / `hover-primary` | 100.000% (size 650x1638 vs 650x900), 8 token mismatches, 0 axe fails |
| page-settings__phone-l__hover-nav | #1021 | `page-settings` / `hover-nav` | 100.000% (size 650x1638 vs 650x900), 8 token mismatches, 0 axe fails |
| page-settings__phone-l__focus-nav | #1021 | `page-settings` / `focus-nav` | 100.000% (size 650x1638 vs 650x900), 8 token mismatches, 0 axe fails |
| dialogs__phone-l__documents | #1021 | `dialogs` / `documents` | 24.227% (198578 px), 14 token mismatches, 0 axe fails |
| dialogs__phone-l__confirm-receipt | #1021 | `dialogs` / `confirm-receipt` | 38.669% (316948 px), 13 token mismatches, 0 axe fails |
| dialogs__phone-l__supplier-receipt | #1021 | `dialogs` / `supplier-receipt` | action error: 100.000% (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__phone-l__api-key-created | #1021 | `dialogs` / `api-key-created` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__shortfall-decision-recorded | #1021 | `error-and-after-action` / `shortfall-decision-recorded` | 0.143% (1175 px), 4 token mismatches, 0 axe fails |
| error-and-after-action__phone-l__documents-issue-enabled | #1021 | `error-and-after-action` / `documents-issue-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__documents-issued | #1021 | `error-and-after-action` / `documents-issued` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__stock-disabled-after-issue | #1021 | `error-and-after-action` / `stock-disabled-after-issue` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__receipt-dialog-enabled | #1021 | `error-and-after-action` / `receipt-dialog-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__receipt-missing-ref-toast | #1021 | `error-and-after-action` / `receipt-missing-ref-toast` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__cancel-dialog | #1021 | `error-and-after-action` / `cancel-dialog` | action error: 100.000% (error: app click dialog button:text-is("Cancellation process"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__cancel-no-reason-toast | #1021 | `error-and-after-action` / `cancel-no-reason-toast` | action error: 100.000% (error: app click dialog button:text-is("Cancellation process"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__stock-reserved | #1021 | `error-and-after-action` / `stock-reserved` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__stock-review-toast | #1021 | `error-and-after-action` / `stock-review-toast` | action error: 100.000% (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__settings-key-created-closed | #1021 | `error-and-after-action` / `settings-key-created-closed` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__phone-l__settings-revoke-dialog | #1021 | `error-and-after-action` / `settings-revoke-dialog` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| page-received-and-due__mobile__default | #1021 | `page-received-and-due` / `default` | 100.000% (size 390x1701 vs 390x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__mobile__hover-primary | #1021 | `page-received-and-due` / `hover-primary` | 100.000% (size 390x1701 vs 390x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__mobile__hover-nav | #1021 | `page-received-and-due` / `hover-nav` | 100.000% (size 390x1701 vs 390x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__mobile__focus-nav | #1021 | `page-received-and-due` / `focus-nav` | 100.000% (size 390x1701 vs 390x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile__default | #1021 | `page-stock` / `default` | 100.000% (size 390x1710 vs 390x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile__hover-primary | #1021 | `page-stock` / `hover-primary` | 100.000% (size 390x1710 vs 390x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile__hover-nav | #1021 | `page-stock` / `hover-nav` | 100.000% (size 390x1710 vs 390x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile__focus-nav | #1021 | `page-stock` / `focus-nav` | 100.000% (size 390x1710 vs 390x900), 10 token mismatches, 0 axe fails |
| page-activity-history__mobile__default | #1021 | `page-activity-history` / `default` | 100.000% (size 390x1138 vs 390x900), 4 token mismatches, 0 axe fails |
| page-activity-history__mobile__hover-primary | #1021 | `page-activity-history` / `hover-primary` | 100.000% (size 390x1138 vs 390x900), 4 token mismatches, 0 axe fails |
| page-activity-history__mobile__hover-nav | #1021 | `page-activity-history` / `hover-nav` | 100.000% (size 390x1138 vs 390x900), 4 token mismatches, 0 axe fails |
| page-activity-history__mobile__focus-nav | #1021 | `page-activity-history` / `focus-nav` | 100.000% (size 390x1138 vs 390x900), 4 token mismatches, 0 axe fails |
| page-settings__mobile__default | #1021 | `page-settings` / `default` | 100.000% (size 390x1946 vs 390x900), 8 token mismatches, 0 axe fails |
| page-settings__mobile__hover-primary | #1021 | `page-settings` / `hover-primary` | 100.000% (size 390x1946 vs 390x900), 8 token mismatches, 0 axe fails |
| page-settings__mobile__hover-nav | #1021 | `page-settings` / `hover-nav` | 100.000% (size 390x1946 vs 390x900), 8 token mismatches, 0 axe fails |
| page-settings__mobile__focus-nav | #1021 | `page-settings` / `focus-nav` | 100.000% (size 390x1946 vs 390x900), 8 token mismatches, 0 axe fails |
| dialogs__mobile__documents | #1021 | `dialogs` / `documents` | 17.115% (105997 px), 14 token mismatches, 0 axe fails |
| dialogs__mobile__confirm-receipt | #1021 | `dialogs` / `confirm-receipt` | 27.863% (172561 px), 13 token mismatches, 0 axe fails |
| dialogs__mobile__supplier-receipt | #1021 | `dialogs` / `supplier-receipt` | action error: 100.000% (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile__api-key-created | #1021 | `dialogs` / `api-key-created` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__shortfall-decision-recorded | #1021 | `error-and-after-action` / `shortfall-decision-recorded` | 0.201% (1242 px), 4 token mismatches, 0 axe fails |
| error-and-after-action__mobile__documents-issue-enabled | #1021 | `error-and-after-action` / `documents-issue-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__documents-issued | #1021 | `error-and-after-action` / `documents-issued` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__stock-disabled-after-issue | #1021 | `error-and-after-action` / `stock-disabled-after-issue` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__receipt-dialog-enabled | #1021 | `error-and-after-action` / `receipt-dialog-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__receipt-missing-ref-toast | #1021 | `error-and-after-action` / `receipt-missing-ref-toast` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__cancel-dialog | #1021 | `error-and-after-action` / `cancel-dialog` | action error: 100.000% (error: app click dialog button:text-is("Cancellation process"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__cancel-no-reason-toast | #1021 | `error-and-after-action` / `cancel-no-reason-toast` | action error: 100.000% (error: app click dialog button:text-is("Cancellation process"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__stock-reserved | #1021 | `error-and-after-action` / `stock-reserved` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__stock-review-toast | #1021 | `error-and-after-action` / `stock-review-toast` | action error: 100.000% (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__settings-key-created-closed | #1021 | `error-and-after-action` / `settings-key-created-closed` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile__settings-revoke-dialog | #1021 | `error-and-after-action` / `settings-revoke-dialog` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| page-received-and-due__mobile-s__default | #1021 | `page-received-and-due` / `default` | 100.000% (size 320x1830 vs 320x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__mobile-s__hover-primary | #1021 | `page-received-and-due` / `hover-primary` | 100.000% (size 320x1830 vs 320x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__mobile-s__hover-nav | #1021 | `page-received-and-due` / `hover-nav` | 100.000% (size 320x1830 vs 320x900), 10 token mismatches, 0 axe fails |
| page-received-and-due__mobile-s__focus-nav | #1021 | `page-received-and-due` / `focus-nav` | 100.000% (size 320x1830 vs 320x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile-s__default | #1021 | `page-stock` / `default` | 100.000% (size 320x1834 vs 320x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile-s__hover-primary | #1021 | `page-stock` / `hover-primary` | 100.000% (size 320x1834 vs 320x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile-s__hover-nav | #1021 | `page-stock` / `hover-nav` | 100.000% (size 320x1834 vs 320x900), 10 token mismatches, 0 axe fails |
| page-stock__mobile-s__focus-nav | #1021 | `page-stock` / `focus-nav` | 100.000% (size 320x1834 vs 320x900), 10 token mismatches, 0 axe fails |
| page-activity-history__mobile-s__default | #1021 | `page-activity-history` / `default` | 100.000% (size 320x1319 vs 320x900), 5 token mismatches, 0 axe fails |
| page-activity-history__mobile-s__hover-primary | #1021 | `page-activity-history` / `hover-primary` | 100.000% (size 320x1319 vs 320x900), 5 token mismatches, 0 axe fails |
| page-activity-history__mobile-s__hover-nav | #1021 | `page-activity-history` / `hover-nav` | 100.000% (size 320x1319 vs 320x900), 5 token mismatches, 0 axe fails |
| page-activity-history__mobile-s__focus-nav | #1021 | `page-activity-history` / `focus-nav` | 100.000% (size 320x1319 vs 320x900), 5 token mismatches, 0 axe fails |
| page-settings__mobile-s__default | #1021 | `page-settings` / `default` | 100.000% (size 320x2115 vs 320x900), 8 token mismatches, 0 axe fails |
| page-settings__mobile-s__hover-primary | #1021 | `page-settings` / `hover-primary` | 100.000% (size 320x2115 vs 320x900), 8 token mismatches, 0 axe fails |
| page-settings__mobile-s__hover-nav | #1021 | `page-settings` / `hover-nav` | 100.000% (size 320x2115 vs 320x900), 8 token mismatches, 0 axe fails |
| page-settings__mobile-s__focus-nav | #1021 | `page-settings` / `focus-nav` | 100.000% (size 320x2115 vs 320x900), 8 token mismatches, 0 axe fails |
| dialogs__mobile-s__documents | #1021 | `dialogs` / `documents` | 16.331% (96732 px), 14 token mismatches, 0 axe fails |
| dialogs__mobile-s__confirm-receipt | #1021 | `dialogs` / `confirm-receipt` | 21.106% (125014 px), 13 token mismatches, 0 axe fails |
| dialogs__mobile-s__supplier-receipt | #1021 | `dialogs` / `supplier-receipt` | action error: 100.000% (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) |
| dialogs__mobile-s__api-key-created | #1021 | `dialogs` / `api-key-created` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__shortfall-decision-recorded | #1021 | `error-and-after-action` / `shortfall-decision-recorded` | 100.000% (size 320x1828 vs 320x1851), 8 token mismatches, 0 axe fails |
| error-and-after-action__mobile-s__documents-issue-enabled | #1021 | `error-and-after-action` / `documents-issue-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__documents-issued | #1021 | `error-and-after-action` / `documents-issued` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__stock-disabled-after-issue | #1021 | `error-and-after-action` / `stock-disabled-after-issue` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__receipt-dialog-enabled | #1021 | `error-and-after-action` / `receipt-dialog-enabled` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__receipt-missing-ref-toast | #1021 | `error-and-after-action` / `receipt-missing-ref-toast` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__cancel-dialog | #1021 | `error-and-after-action` / `cancel-dialog` | action error: 100.000% (error: app click dialog button:text-is("Cancellation process"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__cancel-no-reason-toast | #1021 | `error-and-after-action` / `cancel-no-reason-toast` | action error: 100.000% (error: app click dialog button:text-is("Cancellation process"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__stock-reserved | #1021 | `error-and-after-action` / `stock-reserved` | action error: 100.000% (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__stock-review-toast | #1021 | `error-and-after-action` / `stock-review-toast` | action error: 100.000% (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__settings-key-created-closed | #1021 | `error-and-after-action` / `settings-key-created-closed` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |
| error-and-after-action__mobile-s__settings-revoke-dialog | #1021 | `error-and-after-action` / `settings-revoke-dialog` | action error: 100.000% (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) |

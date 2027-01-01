# UI fidelity gate: FAIL

Prototype: design/prototype/screens | App: http://localhost:5140 | 2027-01-01T20:49:35.147Z
Rules: pixel ratio <= 0.001 (pixelmatch threshold 0.1, AA ignored), 0 token mismatches, 0 axe serious/critical.

| screen__breakpoint__state | pixel diff | token mismatches | axe fails | result |
|---|---|---|---|---|
| page-overview__desktop__default | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__desktop__hover-primary | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__desktop__hover-nav | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__desktop__focus-nav | 0.038% (605 px) | 0 | 0 | PASS |
| page-today__desktop__default | 100.000% (size 1440x1130 vs 1440x900) | 10 | 0 | **FAIL** |
| page-today__desktop__hover-primary | 100.000% (size 1440x1130 vs 1440x900) | 10 | 0 | **FAIL** |
| page-today__desktop__hover-nav | 100.000% (size 1440x1130 vs 1440x900) | 10 | 0 | **FAIL** |
| page-today__desktop__focus-nav | 100.000% (size 1440x1130 vs 1440x900) | 10 | 0 | **FAIL** |
| page-gold-ledger__desktop__default | 100.000% (size 1440x1120 vs 1440x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__desktop__hover-primary | 100.000% (size 1440x1120 vs 1440x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__desktop__hover-nav | 100.000% (size 1440x1120 vs 1440x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__desktop__focus-nav | 100.000% (size 1440x1120 vs 1440x900) | 5 | 0 | **FAIL** |
| page-silver-ledger__desktop__default | 100.000% (size 1440x1250 vs 1440x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__desktop__hover-primary | 100.000% (size 1440x1250 vs 1440x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__desktop__hover-nav | 100.000% (size 1440x1250 vs 1440x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__desktop__focus-nav | 100.000% (size 1440x1250 vs 1440x900) | 14 | 0 | **FAIL** |
| page-reference-rate-pending__desktop__default | 100.000% (size 1440x942 vs 1440x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__desktop__hover-primary | 100.000% (size 1440x942 vs 1440x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__desktop__hover-nav | 100.000% (size 1440x942 vs 1440x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__desktop__focus-nav | 100.000% (size 1440x942 vs 1440x900) | 8 | 0 | **FAIL** |
| page-deliveries__desktop__default | 100.000% (size 1440x1110 vs 1440x900) | 13 | 0 | **FAIL** |
| page-deliveries__desktop__hover-primary | 100.000% (size 1440x1110 vs 1440x900) | 13 | 0 | **FAIL** |
| page-deliveries__desktop__hover-nav | 100.000% (size 1440x1110 vs 1440x900) | 13 | 0 | **FAIL** |
| page-deliveries__desktop__focus-nav | 100.000% (size 1440x1110 vs 1440x900) | 13 | 0 | **FAIL** |
| page-received-and-due__desktop__default | 100.000% (size 1440x1109 vs 1440x900) | 10 | 0 | **FAIL** |
| page-received-and-due__desktop__hover-primary | 100.000% (size 1440x1109 vs 1440x900) | 10 | 0 | **FAIL** |
| page-received-and-due__desktop__hover-nav | 100.000% (size 1440x1109 vs 1440x900) | 10 | 0 | **FAIL** |
| page-received-and-due__desktop__focus-nav | 100.000% (size 1440x1109 vs 1440x900) | 10 | 0 | **FAIL** |
| page-stock__desktop__default | 100.000% (size 1440x1163 vs 1440x900) | 10 | 0 | **FAIL** |
| page-stock__desktop__hover-primary | 100.000% (size 1440x1163 vs 1440x900) | 10 | 0 | **FAIL** |
| page-stock__desktop__hover-nav | 100.000% (size 1440x1163 vs 1440x900) | 10 | 0 | **FAIL** |
| page-stock__desktop__focus-nav | 100.000% (size 1440x1163 vs 1440x900) | 10 | 0 | **FAIL** |
| page-contacts__desktop__default | 100.000% (size 1440x1116 vs 1440x900) | 7 | 0 | **FAIL** |
| page-contacts__desktop__hover-primary | 100.000% (size 1440x1116 vs 1440x900) | 7 | 0 | **FAIL** |
| page-contacts__desktop__hover-nav | 100.000% (size 1440x1116 vs 1440x900) | 7 | 0 | **FAIL** |
| page-contacts__desktop__focus-nav | 100.000% (size 1440x1116 vs 1440x900) | 7 | 0 | **FAIL** |
| page-activity-history__desktop__default | 100.000% (size 1440x1048 vs 1440x900) | 4 | 0 | **FAIL** |
| page-activity-history__desktop__hover-primary | 100.000% (size 1440x1048 vs 1440x900) | 4 | 0 | **FAIL** |
| page-activity-history__desktop__hover-nav | 100.000% (size 1440x1048 vs 1440x900) | 4 | 0 | **FAIL** |
| page-activity-history__desktop__focus-nav | 100.000% (size 1440x1048 vs 1440x900) | 4 | 0 | **FAIL** |
| page-settings__desktop__default | 100.000% (size 1440x1520 vs 1440x900) | 8 | 0 | **FAIL** |
| page-settings__desktop__hover-primary | 100.000% (size 1440x1520 vs 1440x900) | 8 | 0 | **FAIL** |
| page-settings__desktop__hover-nav | 100.000% (size 1440x1520 vs 1440x900) | 8 | 0 | **FAIL** |
| page-settings__desktop__focus-nav | 100.000% (size 1440x1520 vs 1440x900) | 8 | 0 | **FAIL** |
| dialogs__desktop__new-booking | 47.435% (762989 px) | 15 | 0 | **FAIL** |
| dialogs__desktop__new-booking-focus-field | n/a (error: app focus dialog input[type=number]: locator.focus: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__desktop__gold-select-inline | n/a (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__desktop__gold-select-dialog-source | n/a (error: app click #content button:text-is("Edit / create gold booking"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__desktop__silver-select-inline | n/a (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__desktop__weight-history | n/a (error: app click #content button:text-is("Weight history & apply carried weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__desktop__settle-weight | n/a (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__desktop__settle-weight-focus | n/a (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__desktop__payment-shortfall | n/a (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__desktop__documents | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__desktop__confirm-receipt | n/a (error: app click #content button:text-is("Confirm receipt"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__desktop__supplier-receipt | n/a (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__desktop__api-key-created | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__desktop__shortfall-decision-recorded | n/a (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__desktop__documents-issue-enabled | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__desktop__documents-issued | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__desktop__stock-disabled-after-issue | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__desktop__receipt-dialog-enabled | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__desktop__receipt-missing-ref-toast | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__desktop__cancel-dialog | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__desktop__cancel-no-reason-toast | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__desktop__stock-reserved | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__desktop__stock-review-toast | n/a (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__desktop__contacts-add-toast | n/a (error: app click #content button:text-is("Add company or contact"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__desktop__settings-key-created-closed | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__desktop__settings-revoke-dialog | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| page-overview__laptop__default | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__laptop__hover-primary | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__laptop__hover-nav | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__laptop__focus-nav | 0.042% (605 px) | 0 | 0 | PASS |
| page-today__laptop__default | 100.000% (size 1280x1130 vs 1280x900) | 10 | 0 | **FAIL** |
| page-today__laptop__hover-primary | 100.000% (size 1280x1130 vs 1280x900) | 10 | 0 | **FAIL** |
| page-today__laptop__hover-nav | 100.000% (size 1280x1130 vs 1280x900) | 10 | 0 | **FAIL** |
| page-today__laptop__focus-nav | 100.000% (size 1280x1130 vs 1280x900) | 10 | 0 | **FAIL** |
| page-gold-ledger__laptop__default | 100.000% (size 1280x1120 vs 1280x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__laptop__hover-primary | 100.000% (size 1280x1120 vs 1280x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__laptop__hover-nav | 100.000% (size 1280x1120 vs 1280x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__laptop__focus-nav | 100.000% (size 1280x1120 vs 1280x900) | 5 | 0 | **FAIL** |
| page-silver-ledger__laptop__default | 100.000% (size 1280x1250 vs 1280x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__laptop__hover-primary | 100.000% (size 1280x1250 vs 1280x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__laptop__hover-nav | 100.000% (size 1280x1250 vs 1280x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__laptop__focus-nav | 100.000% (size 1280x1250 vs 1280x900) | 14 | 0 | **FAIL** |
| page-reference-rate-pending__laptop__default | 100.000% (size 1280x942 vs 1280x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__laptop__hover-primary | 100.000% (size 1280x942 vs 1280x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__laptop__hover-nav | 100.000% (size 1280x942 vs 1280x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__laptop__focus-nav | 100.000% (size 1280x942 vs 1280x900) | 8 | 0 | **FAIL** |
| page-deliveries__laptop__default | 100.000% (size 1280x1110 vs 1280x900) | 13 | 0 | **FAIL** |
| page-deliveries__laptop__hover-primary | 100.000% (size 1280x1110 vs 1280x900) | 13 | 0 | **FAIL** |
| page-deliveries__laptop__hover-nav | 100.000% (size 1280x1110 vs 1280x900) | 13 | 0 | **FAIL** |
| page-deliveries__laptop__focus-nav | 100.000% (size 1280x1110 vs 1280x900) | 13 | 0 | **FAIL** |
| page-received-and-due__laptop__default | 100.000% (size 1280x1109 vs 1280x900) | 10 | 0 | **FAIL** |
| page-received-and-due__laptop__hover-primary | 100.000% (size 1280x1109 vs 1280x900) | 10 | 0 | **FAIL** |
| page-received-and-due__laptop__hover-nav | 100.000% (size 1280x1109 vs 1280x900) | 10 | 0 | **FAIL** |
| page-received-and-due__laptop__focus-nav | 100.000% (size 1280x1109 vs 1280x900) | 10 | 0 | **FAIL** |
| page-stock__laptop__default | 100.000% (size 1280x1182 vs 1280x900) | 10 | 0 | **FAIL** |
| page-stock__laptop__hover-primary | 100.000% (size 1280x1182 vs 1280x900) | 10 | 0 | **FAIL** |
| page-stock__laptop__hover-nav | 100.000% (size 1280x1182 vs 1280x900) | 10 | 0 | **FAIL** |
| page-stock__laptop__focus-nav | 100.000% (size 1280x1182 vs 1280x900) | 10 | 0 | **FAIL** |
| page-contacts__laptop__default | 100.000% (size 1280x1116 vs 1280x900) | 7 | 0 | **FAIL** |
| page-contacts__laptop__hover-primary | 100.000% (size 1280x1116 vs 1280x900) | 7 | 0 | **FAIL** |
| page-contacts__laptop__hover-nav | 100.000% (size 1280x1116 vs 1280x900) | 7 | 0 | **FAIL** |
| page-contacts__laptop__focus-nav | 100.000% (size 1280x1116 vs 1280x900) | 7 | 0 | **FAIL** |
| page-activity-history__laptop__default | 100.000% (size 1280x1048 vs 1280x900) | 4 | 0 | **FAIL** |
| page-activity-history__laptop__hover-primary | 100.000% (size 1280x1048 vs 1280x900) | 4 | 0 | **FAIL** |
| page-activity-history__laptop__hover-nav | 100.000% (size 1280x1048 vs 1280x900) | 4 | 0 | **FAIL** |
| page-activity-history__laptop__focus-nav | 100.000% (size 1280x1048 vs 1280x900) | 4 | 0 | **FAIL** |
| page-settings__laptop__default | 100.000% (size 1280x1540 vs 1280x900) | 8 | 0 | **FAIL** |
| page-settings__laptop__hover-primary | 100.000% (size 1280x1540 vs 1280x900) | 8 | 0 | **FAIL** |
| page-settings__laptop__hover-nav | 100.000% (size 1280x1540 vs 1280x900) | 8 | 0 | **FAIL** |
| page-settings__laptop__focus-nav | 100.000% (size 1280x1540 vs 1280x900) | 8 | 0 | **FAIL** |
| dialogs__laptop__new-booking | 43.522% (622265 px) | 15 | 0 | **FAIL** |
| dialogs__laptop__new-booking-focus-field | n/a (error: app focus dialog input[type=number]: locator.focus: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__laptop__gold-select-inline | n/a (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__laptop__gold-select-dialog-source | n/a (error: app click #content button:text-is("Edit / create gold booking"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__laptop__silver-select-inline | n/a (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__laptop__weight-history | n/a (error: app click #content button:text-is("Weight history & apply carried weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__laptop__settle-weight | n/a (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__laptop__settle-weight-focus | n/a (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__laptop__payment-shortfall | n/a (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__laptop__documents | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__laptop__confirm-receipt | n/a (error: app click #content button:text-is("Confirm receipt"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__laptop__supplier-receipt | n/a (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__laptop__api-key-created | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__laptop__shortfall-decision-recorded | n/a (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__laptop__documents-issue-enabled | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__laptop__documents-issued | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__laptop__stock-disabled-after-issue | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__laptop__receipt-dialog-enabled | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__laptop__receipt-missing-ref-toast | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__laptop__cancel-dialog | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__laptop__cancel-no-reason-toast | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__laptop__stock-reserved | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__laptop__stock-review-toast | n/a (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__laptop__contacts-add-toast | n/a (error: app click #content button:text-is("Add company or contact"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__laptop__settings-key-created-closed | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__laptop__settings-revoke-dialog | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| page-overview__tablet-l__default | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__tablet-l__hover-primary | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__tablet-l__hover-nav | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__tablet-l__focus-nav | 0.042% (605 px) | 0 | 0 | PASS |
| page-today__tablet-l__default | 100.000% (size 900x1122 vs 900x900) | 10 | 0 | **FAIL** |
| page-today__tablet-l__hover-primary | 100.000% (size 900x1122 vs 900x900) | 10 | 0 | **FAIL** |
| page-today__tablet-l__hover-nav | 100.000% (size 900x1122 vs 900x900) | 10 | 0 | **FAIL** |
| page-today__tablet-l__focus-nav | 100.000% (size 900x1122 vs 900x900) | 10 | 0 | **FAIL** |
| page-gold-ledger__tablet-l__default | 100.000% (size 900x1189 vs 900x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__tablet-l__hover-primary | 100.000% (size 900x1189 vs 900x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__tablet-l__hover-nav | 100.000% (size 900x1189 vs 900x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__tablet-l__focus-nav | 100.000% (size 900x1189 vs 900x900) | 5 | 0 | **FAIL** |
| page-silver-ledger__tablet-l__default | 100.000% (size 900x1319 vs 900x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__tablet-l__hover-primary | 100.000% (size 900x1319 vs 900x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__tablet-l__hover-nav | 100.000% (size 900x1319 vs 900x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__tablet-l__focus-nav | 100.000% (size 900x1319 vs 900x900) | 14 | 0 | **FAIL** |
| page-reference-rate-pending__tablet-l__default | 100.000% (size 900x934 vs 900x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__tablet-l__hover-primary | 100.000% (size 900x934 vs 900x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__tablet-l__hover-nav | 100.000% (size 900x934 vs 900x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__tablet-l__focus-nav | 100.000% (size 900x934 vs 900x900) | 8 | 0 | **FAIL** |
| page-deliveries__tablet-l__default | 100.000% (size 900x1273 vs 900x900) | 13 | 0 | **FAIL** |
| page-deliveries__tablet-l__hover-primary | 100.000% (size 900x1273 vs 900x900) | 13 | 0 | **FAIL** |
| page-deliveries__tablet-l__hover-nav | 100.000% (size 900x1273 vs 900x900) | 13 | 0 | **FAIL** |
| page-deliveries__tablet-l__focus-nav | 100.000% (size 900x1273 vs 900x900) | 13 | 0 | **FAIL** |
| page-received-and-due__tablet-l__default | 100.000% (size 900x1474 vs 900x900) | 10 | 0 | **FAIL** |
| page-received-and-due__tablet-l__hover-primary | 100.000% (size 900x1474 vs 900x900) | 10 | 0 | **FAIL** |
| page-received-and-due__tablet-l__hover-nav | 100.000% (size 900x1474 vs 900x900) | 10 | 0 | **FAIL** |
| page-received-and-due__tablet-l__focus-nav | 100.000% (size 900x1474 vs 900x900) | 10 | 0 | **FAIL** |
| page-stock__tablet-l__default | 100.000% (size 900x1460 vs 900x900) | 10 | 0 | **FAIL** |
| page-stock__tablet-l__hover-primary | 100.000% (size 900x1460 vs 900x900) | 10 | 0 | **FAIL** |
| page-stock__tablet-l__hover-nav | 100.000% (size 900x1460 vs 900x900) | 10 | 0 | **FAIL** |
| page-stock__tablet-l__focus-nav | 100.000% (size 900x1460 vs 900x900) | 10 | 0 | **FAIL** |
| page-contacts__tablet-l__default | 100.000% (size 900x1108 vs 900x900) | 7 | 0 | **FAIL** |
| page-contacts__tablet-l__hover-primary | 100.000% (size 900x1108 vs 900x900) | 7 | 0 | **FAIL** |
| page-contacts__tablet-l__hover-nav | 100.000% (size 900x1108 vs 900x900) | 7 | 0 | **FAIL** |
| page-contacts__tablet-l__focus-nav | 100.000% (size 900x1108 vs 900x900) | 7 | 0 | **FAIL** |
| page-activity-history__tablet-l__default | 100.000% (size 900x1060 vs 900x900) | 4 | 0 | **FAIL** |
| page-activity-history__tablet-l__hover-primary | 100.000% (size 900x1060 vs 900x900) | 4 | 0 | **FAIL** |
| page-activity-history__tablet-l__hover-nav | 100.000% (size 900x1060 vs 900x900) | 4 | 0 | **FAIL** |
| page-activity-history__tablet-l__focus-nav | 100.000% (size 900x1060 vs 900x900) | 4 | 0 | **FAIL** |
| page-settings__tablet-l__default | 100.000% (size 900x1554 vs 900x900) | 8 | 0 | **FAIL** |
| page-settings__tablet-l__hover-primary | 100.000% (size 900x1554 vs 900x900) | 8 | 0 | **FAIL** |
| page-settings__tablet-l__hover-nav | 100.000% (size 900x1554 vs 900x900) | 8 | 0 | **FAIL** |
| page-settings__tablet-l__focus-nav | 100.000% (size 900x1554 vs 900x900) | 8 | 0 | **FAIL** |
| dialogs__tablet-l__new-booking | 20.676% (301276 px) | 15 | 0 | **FAIL** |
| dialogs__tablet-l__new-booking-focus-field | n/a (error: app focus dialog input[type=number]: locator.focus: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet-l__gold-select-inline | n/a (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet-l__gold-select-dialog-source | n/a (error: app click #content button:text-is("Edit / create gold booking"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet-l__silver-select-inline | n/a (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet-l__weight-history | n/a (error: app click #content button:text-is("Weight history & apply carried weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet-l__settle-weight | n/a (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet-l__settle-weight-focus | n/a (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet-l__payment-shortfall | n/a (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet-l__documents | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet-l__confirm-receipt | n/a (error: app click #content button:text-is("Confirm receipt"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet-l__supplier-receipt | n/a (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet-l__api-key-created | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet-l__shortfall-decision-recorded | n/a (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet-l__documents-issue-enabled | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet-l__documents-issued | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet-l__stock-disabled-after-issue | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet-l__receipt-dialog-enabled | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet-l__receipt-missing-ref-toast | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet-l__cancel-dialog | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet-l__cancel-no-reason-toast | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet-l__stock-reserved | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet-l__stock-review-toast | n/a (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet-l__contacts-add-toast | n/a (error: app click #content button:text-is("Add company or contact"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet-l__settings-key-created-closed | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet-l__settings-revoke-dialog | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| page-overview__tablet__default | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__tablet__hover-primary | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__tablet__hover-nav | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__tablet__focus-nav | 0.047% (605 px) | 0 | 0 | PASS |
| page-today__tablet__default | 100.000% (size 768x1170 vs 768x900) | 10 | 0 | **FAIL** |
| page-today__tablet__hover-primary | 100.000% (size 768x1170 vs 768x900) | 10 | 0 | **FAIL** |
| page-today__tablet__hover-nav | 100.000% (size 768x1170 vs 768x900) | 10 | 0 | **FAIL** |
| page-today__tablet__focus-nav | 100.000% (size 768x1170 vs 768x900) | 10 | 0 | **FAIL** |
| page-gold-ledger__tablet__default | 100.000% (size 768x1260 vs 768x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__tablet__hover-primary | 100.000% (size 768x1260 vs 768x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__tablet__hover-nav | 100.000% (size 768x1260 vs 768x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__tablet__focus-nav | 100.000% (size 768x1260 vs 768x900) | 5 | 0 | **FAIL** |
| page-silver-ledger__tablet__default | 100.000% (size 768x1367 vs 768x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__tablet__hover-primary | 100.000% (size 768x1367 vs 768x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__tablet__hover-nav | 100.000% (size 768x1367 vs 768x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__tablet__focus-nav | 100.000% (size 768x1367 vs 768x900) | 14 | 0 | **FAIL** |
| page-reference-rate-pending__tablet__default | 100.000% (size 768x1005 vs 768x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__tablet__hover-primary | 100.000% (size 768x1005 vs 768x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__tablet__hover-nav | 100.000% (size 768x1005 vs 768x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__tablet__focus-nav | 100.000% (size 768x1005 vs 768x900) | 8 | 0 | **FAIL** |
| page-deliveries__tablet__default | 100.000% (size 768x1321 vs 768x900) | 13 | 0 | **FAIL** |
| page-deliveries__tablet__hover-primary | 100.000% (size 768x1321 vs 768x900) | 13 | 0 | **FAIL** |
| page-deliveries__tablet__hover-nav | 100.000% (size 768x1321 vs 768x900) | 13 | 0 | **FAIL** |
| page-deliveries__tablet__focus-nav | 100.000% (size 768x1321 vs 768x900) | 13 | 0 | **FAIL** |
| page-received-and-due__tablet__default | 100.000% (size 768x1544 vs 768x900) | 10 | 0 | **FAIL** |
| page-received-and-due__tablet__hover-primary | 100.000% (size 768x1544 vs 768x900) | 10 | 0 | **FAIL** |
| page-received-and-due__tablet__hover-nav | 100.000% (size 768x1544 vs 768x900) | 10 | 0 | **FAIL** |
| page-received-and-due__tablet__focus-nav | 100.000% (size 768x1544 vs 768x900) | 10 | 0 | **FAIL** |
| page-stock__tablet__default | 100.000% (size 768x1528 vs 768x900) | 10 | 0 | **FAIL** |
| page-stock__tablet__hover-primary | 100.000% (size 768x1528 vs 768x900) | 10 | 0 | **FAIL** |
| page-stock__tablet__hover-nav | 100.000% (size 768x1528 vs 768x900) | 10 | 0 | **FAIL** |
| page-stock__tablet__focus-nav | 100.000% (size 768x1528 vs 768x900) | 10 | 0 | **FAIL** |
| page-contacts__tablet__default | 100.000% (size 768x1156 vs 768x900) | 7 | 0 | **FAIL** |
| page-contacts__tablet__hover-primary | 100.000% (size 768x1156 vs 768x900) | 7 | 0 | **FAIL** |
| page-contacts__tablet__hover-nav | 100.000% (size 768x1156 vs 768x900) | 7 | 0 | **FAIL** |
| page-contacts__tablet__focus-nav | 100.000% (size 768x1156 vs 768x900) | 7 | 0 | **FAIL** |
| page-activity-history__tablet__default | 100.000% (size 768x1108 vs 768x900) | 4 | 0 | **FAIL** |
| page-activity-history__tablet__hover-primary | 100.000% (size 768x1108 vs 768x900) | 4 | 0 | **FAIL** |
| page-activity-history__tablet__hover-nav | 100.000% (size 768x1108 vs 768x900) | 4 | 0 | **FAIL** |
| page-activity-history__tablet__focus-nav | 100.000% (size 768x1108 vs 768x900) | 4 | 0 | **FAIL** |
| page-settings__tablet__default | 100.000% (size 768x1602 vs 768x900) | 8 | 0 | **FAIL** |
| page-settings__tablet__hover-primary | 100.000% (size 768x1602 vs 768x900) | 8 | 0 | **FAIL** |
| page-settings__tablet__hover-nav | 100.000% (size 768x1602 vs 768x900) | 8 | 0 | **FAIL** |
| page-settings__tablet__focus-nav | 100.000% (size 768x1602 vs 768x900) | 8 | 0 | **FAIL** |
| dialogs__tablet__new-booking | 15.197% (194556 px) | 15 | 0 | **FAIL** |
| dialogs__tablet__new-booking-focus-field | n/a (error: app focus dialog input[type=number]: locator.focus: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet__gold-select-inline | n/a (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet__gold-select-dialog-source | n/a (error: app click #content button:text-is("Edit / create gold booking"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet__silver-select-inline | n/a (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet__weight-history | n/a (error: app click #content button:text-is("Weight history & apply carried weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet__settle-weight | n/a (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet__settle-weight-focus | n/a (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet__payment-shortfall | n/a (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet__documents | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet__confirm-receipt | n/a (error: app click #content button:text-is("Confirm receipt"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet__supplier-receipt | n/a (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__tablet__api-key-created | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet__shortfall-decision-recorded | n/a (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet__documents-issue-enabled | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet__documents-issued | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet__stock-disabled-after-issue | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet__receipt-dialog-enabled | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet__receipt-missing-ref-toast | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet__cancel-dialog | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet__cancel-no-reason-toast | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet__stock-reserved | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet__stock-review-toast | n/a (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet__contacts-add-toast | n/a (error: app click #content button:text-is("Add company or contact"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet__settings-key-created-closed | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__tablet__settings-revoke-dialog | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| page-overview__phone-l__default | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__phone-l__hover-primary | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__phone-l__hover-nav | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__phone-l__focus-nav | 0.056% (597 px) | 0 | 0 | PASS |
| page-today__phone-l__default | 100.000% (size 650x1034 vs 650x900) | 10 | 0 | **FAIL** |
| page-today__phone-l__hover-primary | 100.000% (size 650x1034 vs 650x900) | 10 | 0 | **FAIL** |
| page-today__phone-l__hover-nav | 100.000% (size 650x1034 vs 650x900) | 10 | 0 | **FAIL** |
| page-today__phone-l__focus-nav | 100.000% (size 650x1034 vs 650x900) | 10 | 0 | **FAIL** |
| page-gold-ledger__phone-l__default | 100.000% (size 650x1207 vs 650x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__phone-l__hover-primary | 100.000% (size 650x1207 vs 650x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__phone-l__hover-nav | 100.000% (size 650x1207 vs 650x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__phone-l__focus-nav | 100.000% (size 650x1207 vs 650x900) | 5 | 0 | **FAIL** |
| page-silver-ledger__phone-l__default | 100.000% (size 650x1479 vs 650x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__phone-l__hover-primary | 100.000% (size 650x1479 vs 650x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__phone-l__hover-nav | 100.000% (size 650x1479 vs 650x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__phone-l__focus-nav | 100.000% (size 650x1479 vs 650x900) | 14 | 0 | **FAIL** |
| page-reference-rate-pending__phone-l__default | 100.000% (size 650x961 vs 650x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__phone-l__hover-primary | 100.000% (size 650x961 vs 650x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__phone-l__hover-nav | 100.000% (size 650x961 vs 650x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__phone-l__focus-nav | 100.000% (size 650x961 vs 650x900) | 8 | 0 | **FAIL** |
| page-deliveries__phone-l__default | 100.000% (size 650x1261 vs 650x900) | 13 | 0 | **FAIL** |
| page-deliveries__phone-l__hover-primary | 100.000% (size 650x1261 vs 650x900) | 13 | 0 | **FAIL** |
| page-deliveries__phone-l__hover-nav | 100.000% (size 650x1261 vs 650x900) | 13 | 0 | **FAIL** |
| page-deliveries__phone-l__focus-nav | 100.000% (size 650x1261 vs 650x900) | 13 | 0 | **FAIL** |
| page-received-and-due__phone-l__default | 100.000% (size 650x1599 vs 650x900) | 10 | 0 | **FAIL** |
| page-received-and-due__phone-l__hover-primary | 100.000% (size 650x1599 vs 650x900) | 10 | 0 | **FAIL** |
| page-received-and-due__phone-l__hover-nav | 100.000% (size 650x1599 vs 650x900) | 10 | 0 | **FAIL** |
| page-received-and-due__phone-l__focus-nav | 100.000% (size 650x1599 vs 650x900) | 10 | 0 | **FAIL** |
| page-stock__phone-l__default | 100.000% (size 650x1375 vs 650x900) | 10 | 0 | **FAIL** |
| page-stock__phone-l__hover-primary | 100.000% (size 650x1375 vs 650x900) | 10 | 0 | **FAIL** |
| page-stock__phone-l__hover-nav | 100.000% (size 650x1375 vs 650x900) | 10 | 0 | **FAIL** |
| page-stock__phone-l__focus-nav | 100.000% (size 650x1375 vs 650x900) | 10 | 0 | **FAIL** |
| page-contacts__phone-l__default | 100.000% (size 650x1003 vs 650x900) | 7 | 0 | **FAIL** |
| page-contacts__phone-l__hover-primary | 100.000% (size 650x1003 vs 650x900) | 7 | 0 | **FAIL** |
| page-contacts__phone-l__hover-nav | 100.000% (size 650x1003 vs 650x900) | 7 | 0 | **FAIL** |
| page-contacts__phone-l__focus-nav | 100.000% (size 650x1003 vs 650x900) | 7 | 0 | **FAIL** |
| page-activity-history__phone-l__default | 100.000% (size 650x971 vs 650x900) | 4 | 0 | **FAIL** |
| page-activity-history__phone-l__hover-primary | 100.000% (size 650x971 vs 650x900) | 4 | 0 | **FAIL** |
| page-activity-history__phone-l__hover-nav | 100.000% (size 650x971 vs 650x900) | 4 | 0 | **FAIL** |
| page-activity-history__phone-l__focus-nav | 100.000% (size 650x971 vs 650x900) | 4 | 0 | **FAIL** |
| page-settings__phone-l__default | 100.000% (size 650x1638 vs 650x900) | 8 | 0 | **FAIL** |
| page-settings__phone-l__hover-primary | 100.000% (size 650x1638 vs 650x900) | 8 | 0 | **FAIL** |
| page-settings__phone-l__hover-nav | 100.000% (size 650x1638 vs 650x900) | 8 | 0 | **FAIL** |
| page-settings__phone-l__focus-nav | 100.000% (size 650x1638 vs 650x900) | 8 | 0 | **FAIL** |
| dialogs__phone-l__new-booking | 11.829% (125715 px) | 15 | 0 | **FAIL** |
| dialogs__phone-l__new-booking-focus-field | n/a (error: app focus dialog input[type=number]: locator.focus: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__phone-l__gold-select-inline | n/a (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__phone-l__gold-select-dialog-source | n/a (error: app click #content button:text-is("Edit / create gold booking"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__phone-l__silver-select-inline | n/a (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__phone-l__weight-history | n/a (error: app click #content button:text-is("Weight history & apply carried weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__phone-l__settle-weight | n/a (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__phone-l__settle-weight-focus | n/a (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__phone-l__payment-shortfall | n/a (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__phone-l__documents | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__phone-l__confirm-receipt | n/a (error: app click #content button:text-is("Confirm receipt"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__phone-l__supplier-receipt | n/a (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__phone-l__api-key-created | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__phone-l__shortfall-decision-recorded | n/a (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__phone-l__documents-issue-enabled | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__phone-l__documents-issued | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__phone-l__stock-disabled-after-issue | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__phone-l__receipt-dialog-enabled | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__phone-l__receipt-missing-ref-toast | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__phone-l__cancel-dialog | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__phone-l__cancel-no-reason-toast | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__phone-l__stock-reserved | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__phone-l__stock-review-toast | n/a (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__phone-l__contacts-add-toast | n/a (error: app click #content button:text-is("Add company or contact"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__phone-l__settings-key-created-closed | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__phone-l__settings-revoke-dialog | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| page-overview__mobile__default | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__mobile__hover-primary | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__mobile__hover-nav | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__mobile__focus-nav | 0.081% (597 px) | 0 | 0 | PASS |
| page-today__mobile__default | 100.000% (size 390x1239 vs 390x900) | 11 | 0 | **FAIL** |
| page-today__mobile__hover-primary | 100.000% (size 390x1239 vs 390x900) | 11 | 0 | **FAIL** |
| page-today__mobile__hover-nav | 100.000% (size 390x1239 vs 390x900) | 11 | 0 | **FAIL** |
| page-today__mobile__focus-nav | 100.000% (size 390x1239 vs 390x900) | 11 | 0 | **FAIL** |
| page-gold-ledger__mobile__default | 100.000% (size 390x1436 vs 390x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__mobile__hover-primary | 100.000% (size 390x1436 vs 390x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__mobile__hover-nav | 100.000% (size 390x1436 vs 390x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__mobile__focus-nav | 100.000% (size 390x1436 vs 390x900) | 5 | 0 | **FAIL** |
| page-silver-ledger__mobile__default | 100.000% (size 390x1773 vs 390x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__mobile__hover-primary | 100.000% (size 390x1773 vs 390x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__mobile__hover-nav | 100.000% (size 390x1773 vs 390x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__mobile__focus-nav | 100.000% (size 390x1773 vs 390x900) | 14 | 0 | **FAIL** |
| page-reference-rate-pending__mobile__default | 100.000% (size 390x1146 vs 390x900) | 9 | 0 | **FAIL** |
| page-reference-rate-pending__mobile__hover-primary | 100.000% (size 390x1146 vs 390x900) | 9 | 0 | **FAIL** |
| page-reference-rate-pending__mobile__hover-nav | 100.000% (size 390x1146 vs 390x900) | 9 | 0 | **FAIL** |
| page-reference-rate-pending__mobile__focus-nav | 100.000% (size 390x1146 vs 390x900) | 9 | 0 | **FAIL** |
| page-deliveries__mobile__default | 100.000% (size 390x1588 vs 390x900) | 13 | 0 | **FAIL** |
| page-deliveries__mobile__hover-primary | 100.000% (size 390x1588 vs 390x900) | 13 | 0 | **FAIL** |
| page-deliveries__mobile__hover-nav | 100.000% (size 390x1588 vs 390x900) | 13 | 0 | **FAIL** |
| page-deliveries__mobile__focus-nav | 100.000% (size 390x1588 vs 390x900) | 13 | 0 | **FAIL** |
| page-received-and-due__mobile__default | 100.000% (size 390x1701 vs 390x900) | 10 | 0 | **FAIL** |
| page-received-and-due__mobile__hover-primary | 100.000% (size 390x1701 vs 390x900) | 10 | 0 | **FAIL** |
| page-received-and-due__mobile__hover-nav | 100.000% (size 390x1701 vs 390x900) | 10 | 0 | **FAIL** |
| page-received-and-due__mobile__focus-nav | 100.000% (size 390x1701 vs 390x900) | 10 | 0 | **FAIL** |
| page-stock__mobile__default | 100.000% (size 390x1710 vs 390x900) | 10 | 0 | **FAIL** |
| page-stock__mobile__hover-primary | 100.000% (size 390x1710 vs 390x900) | 10 | 0 | **FAIL** |
| page-stock__mobile__hover-nav | 100.000% (size 390x1710 vs 390x900) | 10 | 0 | **FAIL** |
| page-stock__mobile__focus-nav | 100.000% (size 390x1710 vs 390x900) | 10 | 0 | **FAIL** |
| page-contacts__mobile__default | 100.000% (size 390x1190 vs 390x900) | 7 | 0 | **FAIL** |
| page-contacts__mobile__hover-primary | 100.000% (size 390x1190 vs 390x900) | 7 | 0 | **FAIL** |
| page-contacts__mobile__hover-nav | 100.000% (size 390x1190 vs 390x900) | 7 | 0 | **FAIL** |
| page-contacts__mobile__focus-nav | 100.000% (size 390x1190 vs 390x900) | 7 | 0 | **FAIL** |
| page-activity-history__mobile__default | 100.000% (size 390x1138 vs 390x900) | 4 | 0 | **FAIL** |
| page-activity-history__mobile__hover-primary | 100.000% (size 390x1138 vs 390x900) | 4 | 0 | **FAIL** |
| page-activity-history__mobile__hover-nav | 100.000% (size 390x1138 vs 390x900) | 4 | 0 | **FAIL** |
| page-activity-history__mobile__focus-nav | 100.000% (size 390x1138 vs 390x900) | 4 | 0 | **FAIL** |
| page-settings__mobile__default | 100.000% (size 390x1946 vs 390x900) | 8 | 0 | **FAIL** |
| page-settings__mobile__hover-primary | 100.000% (size 390x1946 vs 390x900) | 8 | 0 | **FAIL** |
| page-settings__mobile__hover-nav | 100.000% (size 390x1946 vs 390x900) | 8 | 0 | **FAIL** |
| page-settings__mobile__focus-nav | 100.000% (size 390x1946 vs 390x900) | 8 | 0 | **FAIL** |
| dialogs__mobile__new-booking | 12.702% (93875 px) | 15 | 0 | **FAIL** |
| dialogs__mobile__new-booking-focus-field | n/a (error: app focus dialog input[type=number]: locator.focus: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile__gold-select-inline | n/a (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile__gold-select-dialog-source | n/a (error: app click #content button:text-is("Edit / create gold booking"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile__silver-select-inline | n/a (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile__weight-history | n/a (error: app click #content button:text-is("Weight history & apply carried weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile__settle-weight | n/a (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile__settle-weight-focus | n/a (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile__payment-shortfall | n/a (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile__documents | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile__confirm-receipt | n/a (error: app click #content button:text-is("Confirm receipt"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile__supplier-receipt | n/a (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile__api-key-created | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile__shortfall-decision-recorded | n/a (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile__documents-issue-enabled | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile__documents-issued | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile__stock-disabled-after-issue | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile__receipt-dialog-enabled | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile__receipt-missing-ref-toast | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile__cancel-dialog | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile__cancel-no-reason-toast | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile__stock-reserved | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile__stock-review-toast | n/a (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile__contacts-add-toast | n/a (error: app click #content button:text-is("Add company or contact"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile__settings-key-created-closed | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile__settings-revoke-dialog | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| page-overview__mobile-s__default | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__mobile-s__hover-primary | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__mobile-s__hover-nav | 0.000% (0 px) | 0 | 0 | PASS |
| page-overview__mobile-s__focus-nav | 0.095% (597 px) | 0 | 0 | PASS |
| page-today__mobile-s__default | 100.000% (size 320x1356 vs 320x900) | 11 | 0 | **FAIL** |
| page-today__mobile-s__hover-primary | 100.000% (size 320x1356 vs 320x900) | 11 | 0 | **FAIL** |
| page-today__mobile-s__hover-nav | 100.000% (size 320x1356 vs 320x900) | 11 | 0 | **FAIL** |
| page-today__mobile-s__focus-nav | 100.000% (size 320x1356 vs 320x900) | 11 | 0 | **FAIL** |
| page-gold-ledger__mobile-s__default | 100.000% (size 320x1544 vs 320x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__mobile-s__hover-primary | 100.000% (size 320x1544 vs 320x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__mobile-s__hover-nav | 100.000% (size 320x1544 vs 320x900) | 5 | 0 | **FAIL** |
| page-gold-ledger__mobile-s__focus-nav | 100.000% (size 320x1544 vs 320x900) | 5 | 0 | **FAIL** |
| page-silver-ledger__mobile-s__default | 100.000% (size 320x1945 vs 320x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__mobile-s__hover-primary | 100.000% (size 320x1945 vs 320x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__mobile-s__hover-nav | 100.000% (size 320x1945 vs 320x900) | 14 | 0 | **FAIL** |
| page-silver-ledger__mobile-s__focus-nav | 100.000% (size 320x1945 vs 320x900) | 14 | 0 | **FAIL** |
| page-reference-rate-pending__mobile-s__default | 100.000% (size 320x1202 vs 320x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__mobile-s__hover-primary | 100.000% (size 320x1202 vs 320x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__mobile-s__hover-nav | 100.000% (size 320x1202 vs 320x900) | 8 | 0 | **FAIL** |
| page-reference-rate-pending__mobile-s__focus-nav | 100.000% (size 320x1202 vs 320x900) | 8 | 0 | **FAIL** |
| page-deliveries__mobile-s__default | 100.000% (size 320x1851 vs 320x900) | 13 | 0 | **FAIL** |
| page-deliveries__mobile-s__hover-primary | 100.000% (size 320x1851 vs 320x900) | 13 | 0 | **FAIL** |
| page-deliveries__mobile-s__hover-nav | 100.000% (size 320x1851 vs 320x900) | 13 | 0 | **FAIL** |
| page-deliveries__mobile-s__focus-nav | 100.000% (size 320x1851 vs 320x900) | 13 | 0 | **FAIL** |
| page-received-and-due__mobile-s__default | 100.000% (size 320x1830 vs 320x900) | 10 | 0 | **FAIL** |
| page-received-and-due__mobile-s__hover-primary | 100.000% (size 320x1830 vs 320x900) | 10 | 0 | **FAIL** |
| page-received-and-due__mobile-s__hover-nav | 100.000% (size 320x1830 vs 320x900) | 10 | 0 | **FAIL** |
| page-received-and-due__mobile-s__focus-nav | 100.000% (size 320x1830 vs 320x900) | 10 | 0 | **FAIL** |
| page-stock__mobile-s__default | 100.000% (size 320x1834 vs 320x900) | 10 | 0 | **FAIL** |
| page-stock__mobile-s__hover-primary | 100.000% (size 320x1834 vs 320x900) | 10 | 0 | **FAIL** |
| page-stock__mobile-s__hover-nav | 100.000% (size 320x1834 vs 320x900) | 10 | 0 | **FAIL** |
| page-stock__mobile-s__focus-nav | 100.000% (size 320x1834 vs 320x900) | 10 | 0 | **FAIL** |
| page-contacts__mobile-s__default | 100.000% (size 320x1351 vs 320x900) | 7 | 0 | **FAIL** |
| page-contacts__mobile-s__hover-primary | 100.000% (size 320x1351 vs 320x900) | 7 | 0 | **FAIL** |
| page-contacts__mobile-s__hover-nav | 100.000% (size 320x1351 vs 320x900) | 7 | 0 | **FAIL** |
| page-contacts__mobile-s__focus-nav | 100.000% (size 320x1351 vs 320x900) | 7 | 0 | **FAIL** |
| page-activity-history__mobile-s__default | 100.000% (size 320x1319 vs 320x900) | 5 | 0 | **FAIL** |
| page-activity-history__mobile-s__hover-primary | 100.000% (size 320x1319 vs 320x900) | 5 | 0 | **FAIL** |
| page-activity-history__mobile-s__hover-nav | 100.000% (size 320x1319 vs 320x900) | 5 | 0 | **FAIL** |
| page-activity-history__mobile-s__focus-nav | 100.000% (size 320x1319 vs 320x900) | 5 | 0 | **FAIL** |
| page-settings__mobile-s__default | 100.000% (size 320x2115 vs 320x900) | 8 | 0 | **FAIL** |
| page-settings__mobile-s__hover-primary | 100.000% (size 320x2115 vs 320x900) | 8 | 0 | **FAIL** |
| page-settings__mobile-s__hover-nav | 100.000% (size 320x2115 vs 320x900) | 8 | 0 | **FAIL** |
| page-settings__mobile-s__focus-nav | 100.000% (size 320x2115 vs 320x900) | 8 | 0 | **FAIL** |
| dialogs__mobile-s__new-booking | 13.426% (84769 px) | 15 | 0 | **FAIL** |
| dialogs__mobile-s__new-booking-focus-field | n/a (error: app focus dialog input[type=number]: locator.focus: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile-s__gold-select-inline | n/a (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile-s__gold-select-dialog-source | n/a (error: app click #content button:text-is("Edit / create gold booking"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile-s__silver-select-inline | n/a (error: app click #content button:text-is("Select delivery"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile-s__weight-history | n/a (error: app click #content button:text-is("Weight history & apply carried weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile-s__settle-weight | n/a (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile-s__settle-weight-focus | n/a (error: app click #content button:text-is("Settle weight"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile-s__payment-shortfall | n/a (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile-s__documents | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile-s__confirm-receipt | n/a (error: app click #content button:text-is("Confirm receipt"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile-s__supplier-receipt | n/a (error: app click #content button:text-is("Supplier receipt"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| dialogs__mobile-s__api-key-created | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile-s__shortfall-decision-recorded | n/a (error: app click #content button:text-is("Record shortfall release decision"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile-s__documents-issue-enabled | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile-s__documents-issued | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile-s__stock-disabled-after-issue | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile-s__receipt-dialog-enabled | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile-s__receipt-missing-ref-toast | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile-s__cancel-dialog | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile-s__cancel-no-reason-toast | n/a (error: app click #content button:text-is("Documents"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile-s__stock-reserved | n/a (error: app click #content button:text-is("Reserve for DL-2041"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile-s__stock-review-toast | n/a (error: app click #content button:text-is("Review pasted rows"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile-s__contacts-add-toast | n/a (error: app click #content button:text-is("Add company or contact"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile-s__settings-key-created-closed | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |
| error-and-after-action__mobile-s__settings-revoke-dialog | n/a (error: app click #content button:text-is("Create demo API key"): locator.click: Timeout 30000ms exceeded.) | n/a | n/a | **FAIL** |

## Token mismatches (prototype vs app)
| case | selector | prop | prototype | app |
|---|---|---|---|---|
| page-today__desktop__default | `body`[0] | height | 1130px | 717px |
| page-today__desktop__default | `h2`[0] | box.y | 594px | 506px |
| page-today__desktop__default | `button` | count | 13 | 12 |
| page-today__desktop__default | `input` | count | 1 | 0 |
| page-today__desktop__default | `label` | count | 1 | 0 |
| page-today__desktop__default | `.panel`[0] | height | 407px | 126.5px |
| page-today__desktop__default | `.panel`[0] | box.y | 569px | 481px |
| page-today__desktop__default | `.badge` | count | 2 | 0 |
| page-today__desktop__default | `.row` | count | 4 | 0 |
| page-today__desktop__default | `footer`[0] | box.y | 1040px | 627px |
| page-today__desktop__hover-primary | `body`[0] | height | 1130px | 717px |
| page-today__desktop__hover-primary | `h2`[0] | box.y | 594px | 506px |
| page-today__desktop__hover-primary | `button` | count | 13 | 12 |
| page-today__desktop__hover-primary | `input` | count | 1 | 0 |
| page-today__desktop__hover-primary | `label` | count | 1 | 0 |
| page-today__desktop__hover-primary | `.panel`[0] | height | 407px | 126.5px |
| page-today__desktop__hover-primary | `.panel`[0] | box.y | 569px | 481px |
| page-today__desktop__hover-primary | `.badge` | count | 2 | 0 |
| page-today__desktop__hover-primary | `.row` | count | 4 | 0 |
| page-today__desktop__hover-primary | `footer`[0] | box.y | 1040px | 627px |
| page-today__desktop__hover-nav | `body`[0] | height | 1130px | 717px |
| page-today__desktop__hover-nav | `h2`[0] | box.y | 594px | 506px |
| page-today__desktop__hover-nav | `button` | count | 13 | 12 |
| page-today__desktop__hover-nav | `input` | count | 1 | 0 |
| page-today__desktop__hover-nav | `label` | count | 1 | 0 |
| page-today__desktop__hover-nav | `.panel`[0] | height | 407px | 126.5px |
| page-today__desktop__hover-nav | `.panel`[0] | box.y | 569px | 481px |
| page-today__desktop__hover-nav | `.badge` | count | 2 | 0 |
| page-today__desktop__hover-nav | `.row` | count | 4 | 0 |
| page-today__desktop__hover-nav | `footer`[0] | box.y | 1040px | 627px |
| page-today__desktop__focus-nav | `body`[0] | height | 1130px | 717px |
| page-today__desktop__focus-nav | `h2`[0] | box.y | 594px | 506px |
| page-today__desktop__focus-nav | `button` | count | 13 | 12 |
| page-today__desktop__focus-nav | `input` | count | 1 | 0 |
| page-today__desktop__focus-nav | `label` | count | 1 | 0 |
| page-today__desktop__focus-nav | `.panel`[0] | height | 407px | 126.5px |
| page-today__desktop__focus-nav | `.panel`[0] | box.y | 569px | 481px |
| page-today__desktop__focus-nav | `.badge` | count | 2 | 0 |
| page-today__desktop__focus-nav | `.row` | count | 4 | 0 |
| page-today__desktop__focus-nav | `footer`[0] | box.y | 1040px | 627px |
| page-gold-ledger__desktop__default | `body`[0] | height | 1120px | 717px |
| page-gold-ledger__desktop__default | `h2` | count | 2 | 1 |
| page-gold-ledger__desktop__default | `button` | count | 15 | 12 |
| page-gold-ledger__desktop__default | `.panel` | count | 2 | 1 |
| page-gold-ledger__desktop__default | `footer`[0] | box.y | 1030px | 627px |
| page-gold-ledger__desktop__hover-primary | `body`[0] | height | 1120px | 717px |
| page-gold-ledger__desktop__hover-primary | `h2` | count | 2 | 1 |
| page-gold-ledger__desktop__hover-primary | `button` | count | 15 | 12 |
| page-gold-ledger__desktop__hover-primary | `.panel` | count | 2 | 1 |
| page-gold-ledger__desktop__hover-primary | `footer`[0] | box.y | 1030px | 627px |
| page-gold-ledger__desktop__hover-nav | `body`[0] | height | 1120px | 717px |
| page-gold-ledger__desktop__hover-nav | `h2` | count | 2 | 1 |
| page-gold-ledger__desktop__hover-nav | `button` | count | 15 | 12 |
| page-gold-ledger__desktop__hover-nav | `.panel` | count | 2 | 1 |
| page-gold-ledger__desktop__hover-nav | `footer`[0] | box.y | 1030px | 627px |
| page-gold-ledger__desktop__focus-nav | `body`[0] | height | 1120px | 717px |
| page-gold-ledger__desktop__focus-nav | `h2` | count | 2 | 1 |
| page-gold-ledger__desktop__focus-nav | `button` | count | 15 | 12 |
| page-gold-ledger__desktop__focus-nav | `.panel` | count | 2 | 1 |
| page-gold-ledger__desktop__focus-nav | `footer`[0] | box.y | 1030px | 627px |
| page-silver-ledger__desktop__default | `body`[0] | height | 1249.5px | 717px |
| page-silver-ledger__desktop__default | `h2`[0] | box.y | 618px | 506px |
| page-silver-ledger__desktop__default | `h3` | count | 1 | 0 |
| page-silver-ledger__desktop__default | `button` | count | 17 | 12 |
| page-silver-ledger__desktop__default | `button.primary` | count | 3 | 1 |
| page-silver-ledger__desktop__default | `input` | count | 4 | 0 |
| page-silver-ledger__desktop__default | `select` | count | 1 | 0 |
| page-silver-ledger__desktop__default | `label` | count | 5 | 0 |
| page-silver-ledger__desktop__default | `.panel` | count | 3 | 1 |
| page-silver-ledger__desktop__default | `.badge` | count | 1 | 0 |
| page-silver-ledger__desktop__default | `.stat` | count | 2 | 0 |
| page-silver-ledger__desktop__default | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__desktop__default | `.row` | count | 1 | 0 |
| page-silver-ledger__desktop__default | `footer`[0] | box.y | 1160px | 627px |
| page-silver-ledger__desktop__hover-primary | `body`[0] | height | 1249.5px | 717px |
| page-silver-ledger__desktop__hover-primary | `h2`[0] | box.y | 618px | 506px |
| page-silver-ledger__desktop__hover-primary | `h3` | count | 1 | 0 |
| page-silver-ledger__desktop__hover-primary | `button` | count | 17 | 12 |
| page-silver-ledger__desktop__hover-primary | `button.primary` | count | 3 | 1 |
| page-silver-ledger__desktop__hover-primary | `input` | count | 4 | 0 |
| page-silver-ledger__desktop__hover-primary | `select` | count | 1 | 0 |
| page-silver-ledger__desktop__hover-primary | `label` | count | 5 | 0 |
| page-silver-ledger__desktop__hover-primary | `.panel` | count | 3 | 1 |
| page-silver-ledger__desktop__hover-primary | `.badge` | count | 1 | 0 |
| page-silver-ledger__desktop__hover-primary | `.stat` | count | 2 | 0 |
| page-silver-ledger__desktop__hover-primary | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__desktop__hover-primary | `.row` | count | 1 | 0 |
| page-silver-ledger__desktop__hover-primary | `footer`[0] | box.y | 1160px | 627px |
| page-silver-ledger__desktop__hover-nav | `body`[0] | height | 1249.5px | 717px |
| page-silver-ledger__desktop__hover-nav | `h2`[0] | box.y | 618px | 506px |
| page-silver-ledger__desktop__hover-nav | `h3` | count | 1 | 0 |
| page-silver-ledger__desktop__hover-nav | `button` | count | 17 | 12 |
| page-silver-ledger__desktop__hover-nav | `button.primary` | count | 3 | 1 |
| page-silver-ledger__desktop__hover-nav | `input` | count | 4 | 0 |
| page-silver-ledger__desktop__hover-nav | `select` | count | 1 | 0 |
| page-silver-ledger__desktop__hover-nav | `label` | count | 5 | 0 |
| page-silver-ledger__desktop__hover-nav | `.panel` | count | 3 | 1 |
| page-silver-ledger__desktop__hover-nav | `.badge` | count | 1 | 0 |
| page-silver-ledger__desktop__hover-nav | `.stat` | count | 2 | 0 |
| page-silver-ledger__desktop__hover-nav | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__desktop__hover-nav | `.row` | count | 1 | 0 |
| page-silver-ledger__desktop__hover-nav | `footer`[0] | box.y | 1160px | 627px |
| page-silver-ledger__desktop__focus-nav | `body`[0] | height | 1249.5px | 717px |
| page-silver-ledger__desktop__focus-nav | `h2`[0] | box.y | 618px | 506px |
| page-silver-ledger__desktop__focus-nav | `h3` | count | 1 | 0 |
| page-silver-ledger__desktop__focus-nav | `button` | count | 17 | 12 |
| page-silver-ledger__desktop__focus-nav | `button.primary` | count | 3 | 1 |
| page-silver-ledger__desktop__focus-nav | `input` | count | 4 | 0 |
| page-silver-ledger__desktop__focus-nav | `select` | count | 1 | 0 |
| page-silver-ledger__desktop__focus-nav | `label` | count | 5 | 0 |
| page-silver-ledger__desktop__focus-nav | `.panel` | count | 3 | 1 |
| page-silver-ledger__desktop__focus-nav | `.badge` | count | 1 | 0 |
| page-silver-ledger__desktop__focus-nav | `.stat` | count | 2 | 0 |
| page-silver-ledger__desktop__focus-nav | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__desktop__focus-nav | `.row` | count | 1 | 0 |
| page-silver-ledger__desktop__focus-nav | `footer`[0] | box.y | 1160px | 627px |
| page-reference-rate-pending__desktop__default | `body`[0] | height | 942px | 717px |
| page-reference-rate-pending__desktop__default | `button` | count | 13 | 12 |
| page-reference-rate-pending__desktop__default | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__desktop__default | `input` | count | 2 | 0 |
| page-reference-rate-pending__desktop__default | `label` | count | 2 | 0 |
| page-reference-rate-pending__desktop__default | `.panel`[0] | height | 351.5px | 126.5px |
| page-reference-rate-pending__desktop__default | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__desktop__default | `footer`[0] | box.y | 852px | 627px |
| page-reference-rate-pending__desktop__hover-primary | `body`[0] | height | 942px | 717px |
| page-reference-rate-pending__desktop__hover-primary | `button` | count | 13 | 12 |
| page-reference-rate-pending__desktop__hover-primary | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__desktop__hover-primary | `input` | count | 2 | 0 |
| page-reference-rate-pending__desktop__hover-primary | `label` | count | 2 | 0 |
| page-reference-rate-pending__desktop__hover-primary | `.panel`[0] | height | 351.5px | 126.5px |
| page-reference-rate-pending__desktop__hover-primary | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__desktop__hover-primary | `footer`[0] | box.y | 852px | 627px |
| page-reference-rate-pending__desktop__hover-nav | `body`[0] | height | 942px | 717px |
| page-reference-rate-pending__desktop__hover-nav | `button` | count | 13 | 12 |
| page-reference-rate-pending__desktop__hover-nav | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__desktop__hover-nav | `input` | count | 2 | 0 |
| page-reference-rate-pending__desktop__hover-nav | `label` | count | 2 | 0 |
| page-reference-rate-pending__desktop__hover-nav | `.panel`[0] | height | 351.5px | 126.5px |
| page-reference-rate-pending__desktop__hover-nav | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__desktop__hover-nav | `footer`[0] | box.y | 852px | 627px |
| page-reference-rate-pending__desktop__focus-nav | `body`[0] | height | 942px | 717px |
| page-reference-rate-pending__desktop__focus-nav | `button` | count | 13 | 12 |
| page-reference-rate-pending__desktop__focus-nav | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__desktop__focus-nav | `input` | count | 2 | 0 |
| page-reference-rate-pending__desktop__focus-nav | `label` | count | 2 | 0 |
| page-reference-rate-pending__desktop__focus-nav | `.panel`[0] | height | 351.5px | 126.5px |
| page-reference-rate-pending__desktop__focus-nav | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__desktop__focus-nav | `footer`[0] | box.y | 852px | 627px |
| page-deliveries__desktop__default | `body`[0] | height | 1109.5px | 717px |
| page-deliveries__desktop__default | `h2`[0] | width | 235.688px | 1326px |
| page-deliveries__desktop__default | `h2`[0] | box.y | 610px | 506px |
| page-deliveries__desktop__default | `button` | count | 18 | 12 |
| page-deliveries__desktop__default | `button.primary` | count | 2 | 1 |
| page-deliveries__desktop__default | `input` | count | 1 | 0 |
| page-deliveries__desktop__default | `label` | count | 1 | 0 |
| page-deliveries__desktop__default | `.panel`[0] | height | 430.5px | 126.5px |
| page-deliveries__desktop__default | `.panel`[0] | box.y | 569px | 481px |
| page-deliveries__desktop__default | `.notice` | count | 2 | 1 |
| page-deliveries__desktop__default | `.badge` | count | 1 | 0 |
| page-deliveries__desktop__default | `.row` | count | 1 | 0 |
| page-deliveries__desktop__default | `footer`[0] | box.y | 1020px | 627px |
| page-deliveries__desktop__hover-primary | `body`[0] | height | 1109.5px | 717px |
| page-deliveries__desktop__hover-primary | `h2`[0] | width | 235.688px | 1326px |
| page-deliveries__desktop__hover-primary | `h2`[0] | box.y | 610px | 506px |
| page-deliveries__desktop__hover-primary | `button` | count | 18 | 12 |
| page-deliveries__desktop__hover-primary | `button.primary` | count | 2 | 1 |
| page-deliveries__desktop__hover-primary | `input` | count | 1 | 0 |
| page-deliveries__desktop__hover-primary | `label` | count | 1 | 0 |
| page-deliveries__desktop__hover-primary | `.panel`[0] | height | 430.5px | 126.5px |
| page-deliveries__desktop__hover-primary | `.panel`[0] | box.y | 569px | 481px |
| page-deliveries__desktop__hover-primary | `.notice` | count | 2 | 1 |
| page-deliveries__desktop__hover-primary | `.badge` | count | 1 | 0 |
| page-deliveries__desktop__hover-primary | `.row` | count | 1 | 0 |
| page-deliveries__desktop__hover-primary | `footer`[0] | box.y | 1020px | 627px |
| page-deliveries__desktop__hover-nav | `body`[0] | height | 1109.5px | 717px |
| page-deliveries__desktop__hover-nav | `h2`[0] | width | 235.688px | 1326px |
| page-deliveries__desktop__hover-nav | `h2`[0] | box.y | 610px | 506px |
| page-deliveries__desktop__hover-nav | `button` | count | 18 | 12 |
| page-deliveries__desktop__hover-nav | `button.primary` | count | 2 | 1 |
| page-deliveries__desktop__hover-nav | `input` | count | 1 | 0 |
| page-deliveries__desktop__hover-nav | `label` | count | 1 | 0 |
| page-deliveries__desktop__hover-nav | `.panel`[0] | height | 430.5px | 126.5px |
| page-deliveries__desktop__hover-nav | `.panel`[0] | box.y | 569px | 481px |
| page-deliveries__desktop__hover-nav | `.notice` | count | 2 | 1 |
| page-deliveries__desktop__hover-nav | `.badge` | count | 1 | 0 |
| page-deliveries__desktop__hover-nav | `.row` | count | 1 | 0 |
| page-deliveries__desktop__hover-nav | `footer`[0] | box.y | 1020px | 627px |
| page-deliveries__desktop__focus-nav | `body`[0] | height | 1109.5px | 717px |
| page-deliveries__desktop__focus-nav | `h2`[0] | width | 235.688px | 1326px |
| page-deliveries__desktop__focus-nav | `h2`[0] | box.y | 610px | 506px |
| page-deliveries__desktop__focus-nav | `button` | count | 18 | 12 |
| page-deliveries__desktop__focus-nav | `button.primary` | count | 2 | 1 |
| page-deliveries__desktop__focus-nav | `input` | count | 1 | 0 |
| page-deliveries__desktop__focus-nav | `label` | count | 1 | 0 |
| page-deliveries__desktop__focus-nav | `.panel`[0] | height | 430.5px | 126.5px |
| page-deliveries__desktop__focus-nav | `.panel`[0] | box.y | 569px | 481px |
| page-deliveries__desktop__focus-nav | `.notice` | count | 2 | 1 |
| page-deliveries__desktop__focus-nav | `.badge` | count | 1 | 0 |
| page-deliveries__desktop__focus-nav | `.row` | count | 1 | 0 |
| page-deliveries__desktop__focus-nav | `footer`[0] | box.y | 1020px | 627px |
| page-received-and-due__desktop__default | `body`[0] | height | 1108.5px | 717px |
| page-received-and-due__desktop__default | `h2` | count | 2 | 1 |
| page-received-and-due__desktop__default | `button` | count | 13 | 12 |
| page-received-and-due__desktop__default | `button.primary` | count | 2 | 1 |
| page-received-and-due__desktop__default | `input` | count | 4 | 0 |
| page-received-and-due__desktop__default | `select` | count | 2 | 0 |
| page-received-and-due__desktop__default | `label` | count | 6 | 0 |
| page-received-and-due__desktop__default | `.panel` | count | 2 | 1 |
| page-received-and-due__desktop__default | `.notice` | count | 2 | 1 |
| page-received-and-due__desktop__default | `footer`[0] | box.y | 1019px | 627px |
| page-received-and-due__desktop__hover-primary | `body`[0] | height | 1108.5px | 717px |
| page-received-and-due__desktop__hover-primary | `h2` | count | 2 | 1 |
| page-received-and-due__desktop__hover-primary | `button` | count | 13 | 12 |
| page-received-and-due__desktop__hover-primary | `button.primary` | count | 2 | 1 |
| page-received-and-due__desktop__hover-primary | `input` | count | 4 | 0 |
| page-received-and-due__desktop__hover-primary | `select` | count | 2 | 0 |
| page-received-and-due__desktop__hover-primary | `label` | count | 6 | 0 |
| page-received-and-due__desktop__hover-primary | `.panel` | count | 2 | 1 |
| page-received-and-due__desktop__hover-primary | `.notice` | count | 2 | 1 |
| page-received-and-due__desktop__hover-primary | `footer`[0] | box.y | 1019px | 627px |
| page-received-and-due__desktop__hover-nav | `body`[0] | height | 1108.5px | 717px |
| page-received-and-due__desktop__hover-nav | `h2` | count | 2 | 1 |
| page-received-and-due__desktop__hover-nav | `button` | count | 13 | 12 |
| page-received-and-due__desktop__hover-nav | `button.primary` | count | 2 | 1 |
| page-received-and-due__desktop__hover-nav | `input` | count | 4 | 0 |
| page-received-and-due__desktop__hover-nav | `select` | count | 2 | 0 |
| page-received-and-due__desktop__hover-nav | `label` | count | 6 | 0 |
| page-received-and-due__desktop__hover-nav | `.panel` | count | 2 | 1 |
| page-received-and-due__desktop__hover-nav | `.notice` | count | 2 | 1 |
| page-received-and-due__desktop__hover-nav | `footer`[0] | box.y | 1019px | 627px |
| page-received-and-due__desktop__focus-nav | `body`[0] | height | 1108.5px | 717px |
| page-received-and-due__desktop__focus-nav | `h2` | count | 2 | 1 |
| page-received-and-due__desktop__focus-nav | `button` | count | 13 | 12 |
| page-received-and-due__desktop__focus-nav | `button.primary` | count | 2 | 1 |
| page-received-and-due__desktop__focus-nav | `input` | count | 4 | 0 |
| page-received-and-due__desktop__focus-nav | `select` | count | 2 | 0 |
| page-received-and-due__desktop__focus-nav | `label` | count | 6 | 0 |
| page-received-and-due__desktop__focus-nav | `.panel` | count | 2 | 1 |
| page-received-and-due__desktop__focus-nav | `.notice` | count | 2 | 1 |
| page-received-and-due__desktop__focus-nav | `footer`[0] | box.y | 1019px | 627px |
| page-stock__desktop__default | `body`[0] | height | 1162.5px | 717px |
| page-stock__desktop__default | `h2` | count | 2 | 1 |
| page-stock__desktop__default | `button` | count | 15 | 12 |
| page-stock__desktop__default | `input` | count | 1 | 0 |
| page-stock__desktop__default | `select` | count | 1 | 0 |
| page-stock__desktop__default | `label` | count | 3 | 0 |
| page-stock__desktop__default | `.panel` | count | 2 | 1 |
| page-stock__desktop__default | `.badge` | count | 1 | 0 |
| page-stock__desktop__default | `.row` | count | 2 | 0 |
| page-stock__desktop__default | `footer`[0] | box.y | 1073px | 627px |
| page-stock__desktop__hover-primary | `body`[0] | height | 1162.5px | 717px |
| page-stock__desktop__hover-primary | `h2` | count | 2 | 1 |
| page-stock__desktop__hover-primary | `button` | count | 15 | 12 |
| page-stock__desktop__hover-primary | `input` | count | 1 | 0 |
| page-stock__desktop__hover-primary | `select` | count | 1 | 0 |
| page-stock__desktop__hover-primary | `label` | count | 3 | 0 |
| page-stock__desktop__hover-primary | `.panel` | count | 2 | 1 |
| page-stock__desktop__hover-primary | `.badge` | count | 1 | 0 |
| page-stock__desktop__hover-primary | `.row` | count | 2 | 0 |
| page-stock__desktop__hover-primary | `footer`[0] | box.y | 1073px | 627px |
| page-stock__desktop__hover-nav | `body`[0] | height | 1162.5px | 717px |
| page-stock__desktop__hover-nav | `h2` | count | 2 | 1 |
| page-stock__desktop__hover-nav | `button` | count | 15 | 12 |
| page-stock__desktop__hover-nav | `input` | count | 1 | 0 |
| page-stock__desktop__hover-nav | `select` | count | 1 | 0 |
| page-stock__desktop__hover-nav | `label` | count | 3 | 0 |
| page-stock__desktop__hover-nav | `.panel` | count | 2 | 1 |
| page-stock__desktop__hover-nav | `.badge` | count | 1 | 0 |
| page-stock__desktop__hover-nav | `.row` | count | 2 | 0 |
| page-stock__desktop__hover-nav | `footer`[0] | box.y | 1073px | 627px |
| page-stock__desktop__focus-nav | `body`[0] | height | 1162.5px | 717px |
| page-stock__desktop__focus-nav | `h2` | count | 2 | 1 |
| page-stock__desktop__focus-nav | `button` | count | 15 | 12 |
| page-stock__desktop__focus-nav | `input` | count | 1 | 0 |
| page-stock__desktop__focus-nav | `select` | count | 1 | 0 |
| page-stock__desktop__focus-nav | `label` | count | 3 | 0 |
| page-stock__desktop__focus-nav | `.panel` | count | 2 | 1 |
| page-stock__desktop__focus-nav | `.badge` | count | 1 | 0 |
| page-stock__desktop__focus-nav | `.row` | count | 2 | 0 |
| page-stock__desktop__focus-nav | `footer`[0] | box.y | 1073px | 627px |
| page-contacts__desktop__default | `body`[0] | height | 1115.5px | 717px |
| page-contacts__desktop__default | `h2` | count | 2 | 1 |
| page-contacts__desktop__default | `button` | count | 14 | 12 |
| page-contacts__desktop__default | `.panel` | count | 2 | 1 |
| page-contacts__desktop__default | `.badge` | count | 1 | 0 |
| page-contacts__desktop__default | `.row` | count | 2 | 0 |
| page-contacts__desktop__default | `footer`[0] | box.y | 1026px | 627px |
| page-contacts__desktop__hover-primary | `body`[0] | height | 1115.5px | 717px |
| page-contacts__desktop__hover-primary | `h2` | count | 2 | 1 |
| page-contacts__desktop__hover-primary | `button` | count | 14 | 12 |
| page-contacts__desktop__hover-primary | `.panel` | count | 2 | 1 |
| page-contacts__desktop__hover-primary | `.badge` | count | 1 | 0 |
| page-contacts__desktop__hover-primary | `.row` | count | 2 | 0 |
| page-contacts__desktop__hover-primary | `footer`[0] | box.y | 1026px | 627px |
| page-contacts__desktop__hover-nav | `body`[0] | height | 1115.5px | 717px |
| page-contacts__desktop__hover-nav | `h2` | count | 2 | 1 |
| page-contacts__desktop__hover-nav | `button` | count | 14 | 12 |
| page-contacts__desktop__hover-nav | `.panel` | count | 2 | 1 |
| page-contacts__desktop__hover-nav | `.badge` | count | 1 | 0 |
| page-contacts__desktop__hover-nav | `.row` | count | 2 | 0 |
| page-contacts__desktop__hover-nav | `footer`[0] | box.y | 1026px | 627px |
| page-contacts__desktop__focus-nav | `body`[0] | height | 1115.5px | 717px |
| page-contacts__desktop__focus-nav | `h2` | count | 2 | 1 |
| page-contacts__desktop__focus-nav | `button` | count | 14 | 12 |
| page-contacts__desktop__focus-nav | `.panel` | count | 2 | 1 |
| page-contacts__desktop__focus-nav | `.badge` | count | 1 | 0 |
| page-contacts__desktop__focus-nav | `.row` | count | 2 | 0 |
| page-contacts__desktop__focus-nav | `footer`[0] | box.y | 1026px | 627px |
| page-activity-history__desktop__default | `body`[0] | height | 1048px | 717px |
| page-activity-history__desktop__default | `button` | count | 13 | 12 |
| page-activity-history__desktop__default | `.panel`[0] | height | 457.5px | 126.5px |
| page-activity-history__desktop__default | `footer`[0] | box.y | 958px | 627px |
| page-activity-history__desktop__hover-primary | `body`[0] | height | 1048px | 717px |
| page-activity-history__desktop__hover-primary | `button` | count | 13 | 12 |
| page-activity-history__desktop__hover-primary | `.panel`[0] | height | 457.5px | 126.5px |
| page-activity-history__desktop__hover-primary | `footer`[0] | box.y | 958px | 627px |
| page-activity-history__desktop__hover-nav | `body`[0] | height | 1048px | 717px |
| page-activity-history__desktop__hover-nav | `button` | count | 13 | 12 |
| page-activity-history__desktop__hover-nav | `.panel`[0] | height | 457.5px | 126.5px |
| page-activity-history__desktop__hover-nav | `footer`[0] | box.y | 958px | 627px |
| page-activity-history__desktop__focus-nav | `body`[0] | height | 1048px | 717px |
| page-activity-history__desktop__focus-nav | `button` | count | 13 | 12 |
| page-activity-history__desktop__focus-nav | `.panel`[0] | height | 457.5px | 126.5px |
| page-activity-history__desktop__focus-nav | `footer`[0] | box.y | 958px | 627px |
| page-settings__desktop__default | `body`[0] | height | 1520px | 717px |
| page-settings__desktop__default | `h2` | count | 3 | 1 |
| page-settings__desktop__default | `button` | count | 17 | 12 |
| page-settings__desktop__default | `input` | count | 4 | 0 |
| page-settings__desktop__default | `label` | count | 4 | 0 |
| page-settings__desktop__default | `.panel` | count | 3 | 1 |
| page-settings__desktop__default | `.notice` | count | 2 | 1 |
| page-settings__desktop__default | `footer`[0] | box.y | 1430px | 627px |
| page-settings__desktop__hover-primary | `body`[0] | height | 1520px | 717px |
| page-settings__desktop__hover-primary | `h2` | count | 3 | 1 |
| page-settings__desktop__hover-primary | `button` | count | 17 | 12 |
| page-settings__desktop__hover-primary | `input` | count | 4 | 0 |
| page-settings__desktop__hover-primary | `label` | count | 4 | 0 |
| page-settings__desktop__hover-primary | `.panel` | count | 3 | 1 |
| page-settings__desktop__hover-primary | `.notice` | count | 2 | 1 |
| page-settings__desktop__hover-primary | `footer`[0] | box.y | 1430px | 627px |
| page-settings__desktop__hover-nav | `body`[0] | height | 1520px | 717px |
| page-settings__desktop__hover-nav | `h2` | count | 3 | 1 |
| page-settings__desktop__hover-nav | `button` | count | 17 | 12 |
| page-settings__desktop__hover-nav | `input` | count | 4 | 0 |
| page-settings__desktop__hover-nav | `label` | count | 4 | 0 |
| page-settings__desktop__hover-nav | `.panel` | count | 3 | 1 |
| page-settings__desktop__hover-nav | `.notice` | count | 2 | 1 |
| page-settings__desktop__hover-nav | `footer`[0] | box.y | 1430px | 627px |
| page-settings__desktop__focus-nav | `body`[0] | height | 1520px | 717px |
| page-settings__desktop__focus-nav | `h2` | count | 3 | 1 |
| page-settings__desktop__focus-nav | `button` | count | 17 | 12 |
| page-settings__desktop__focus-nav | `input` | count | 4 | 0 |
| page-settings__desktop__focus-nav | `label` | count | 4 | 0 |
| page-settings__desktop__focus-nav | `.panel` | count | 3 | 1 |
| page-settings__desktop__focus-nav | `.notice` | count | 2 | 1 |
| page-settings__desktop__focus-nav | `footer`[0] | box.y | 1430px | 627px |
| dialogs__desktop__new-booking | `h2` | count | 3 | 2 |
| dialogs__desktop__new-booking | `button` | count | 18 | 16 |
| dialogs__desktop__new-booking | `button.primary` | count | 2 | 1 |
| dialogs__desktop__new-booking | `input` | count | 4 | 0 |
| dialogs__desktop__new-booking | `select` | count | 6 | 0 |
| dialogs__desktop__new-booking | `label` | count | 11 | 0 |
| dialogs__desktop__new-booking | `.notice` | count | 2 | 1 |
| dialogs__desktop__new-booking | `dialog`[0] | margin-top | 45px | auto |
| dialogs__desktop__new-booking | `dialog`[0] | margin-right | 380px | auto |
| dialogs__desktop__new-booking | `dialog`[0] | margin-bottom | 45px | auto |
| dialogs__desktop__new-booking | `dialog`[0] | margin-left | 380px | auto |
| dialogs__desktop__new-booking | `dialog`[0] | width | 680px | calc(100% - 32px) |
| dialogs__desktop__new-booking | `dialog`[0] | height | 810px | fit-content |
| dialogs__desktop__new-booking | `dialog`[0] | box.x | 380px | 0px |
| dialogs__desktop__new-booking | `dialog`[0] | box.y | 45px | 0px |
| page-today__laptop__default | `body`[0] | height | 1130px | 717px |
| page-today__laptop__default | `h2`[0] | box.y | 594px | 506px |
| page-today__laptop__default | `button` | count | 13 | 12 |
| page-today__laptop__default | `input` | count | 1 | 0 |
| page-today__laptop__default | `label` | count | 1 | 0 |
| page-today__laptop__default | `.panel`[0] | height | 407px | 126.5px |
| page-today__laptop__default | `.panel`[0] | box.y | 569px | 481px |
| page-today__laptop__default | `.badge` | count | 2 | 0 |
| page-today__laptop__default | `.row` | count | 4 | 0 |
| page-today__laptop__default | `footer`[0] | box.y | 1040px | 627px |
| page-today__laptop__hover-primary | `body`[0] | height | 1130px | 717px |
| page-today__laptop__hover-primary | `h2`[0] | box.y | 594px | 506px |
| page-today__laptop__hover-primary | `button` | count | 13 | 12 |
| page-today__laptop__hover-primary | `input` | count | 1 | 0 |
| page-today__laptop__hover-primary | `label` | count | 1 | 0 |
| page-today__laptop__hover-primary | `.panel`[0] | height | 407px | 126.5px |
| page-today__laptop__hover-primary | `.panel`[0] | box.y | 569px | 481px |
| page-today__laptop__hover-primary | `.badge` | count | 2 | 0 |
| page-today__laptop__hover-primary | `.row` | count | 4 | 0 |
| page-today__laptop__hover-primary | `footer`[0] | box.y | 1040px | 627px |
| page-today__laptop__hover-nav | `body`[0] | height | 1130px | 717px |
| page-today__laptop__hover-nav | `h2`[0] | box.y | 594px | 506px |
| page-today__laptop__hover-nav | `button` | count | 13 | 12 |
| page-today__laptop__hover-nav | `input` | count | 1 | 0 |
| page-today__laptop__hover-nav | `label` | count | 1 | 0 |
| page-today__laptop__hover-nav | `.panel`[0] | height | 407px | 126.5px |
| page-today__laptop__hover-nav | `.panel`[0] | box.y | 569px | 481px |
| page-today__laptop__hover-nav | `.badge` | count | 2 | 0 |
| page-today__laptop__hover-nav | `.row` | count | 4 | 0 |
| page-today__laptop__hover-nav | `footer`[0] | box.y | 1040px | 627px |
| page-today__laptop__focus-nav | `body`[0] | height | 1130px | 717px |
| page-today__laptop__focus-nav | `h2`[0] | box.y | 594px | 506px |
| page-today__laptop__focus-nav | `button` | count | 13 | 12 |
| page-today__laptop__focus-nav | `input` | count | 1 | 0 |
| page-today__laptop__focus-nav | `label` | count | 1 | 0 |
| page-today__laptop__focus-nav | `.panel`[0] | height | 407px | 126.5px |
| page-today__laptop__focus-nav | `.panel`[0] | box.y | 569px | 481px |
| page-today__laptop__focus-nav | `.badge` | count | 2 | 0 |
| page-today__laptop__focus-nav | `.row` | count | 4 | 0 |
| page-today__laptop__focus-nav | `footer`[0] | box.y | 1040px | 627px |
| page-gold-ledger__laptop__default | `body`[0] | height | 1120px | 717px |
| page-gold-ledger__laptop__default | `h2` | count | 2 | 1 |
| page-gold-ledger__laptop__default | `button` | count | 15 | 12 |
| page-gold-ledger__laptop__default | `.panel` | count | 2 | 1 |
| page-gold-ledger__laptop__default | `footer`[0] | box.y | 1030px | 627px |
| page-gold-ledger__laptop__hover-primary | `body`[0] | height | 1120px | 717px |
| page-gold-ledger__laptop__hover-primary | `h2` | count | 2 | 1 |
| page-gold-ledger__laptop__hover-primary | `button` | count | 15 | 12 |
| page-gold-ledger__laptop__hover-primary | `.panel` | count | 2 | 1 |
| page-gold-ledger__laptop__hover-primary | `footer`[0] | box.y | 1030px | 627px |
| page-gold-ledger__laptop__hover-nav | `body`[0] | height | 1120px | 717px |
| page-gold-ledger__laptop__hover-nav | `h2` | count | 2 | 1 |
| page-gold-ledger__laptop__hover-nav | `button` | count | 15 | 12 |
| page-gold-ledger__laptop__hover-nav | `.panel` | count | 2 | 1 |
| page-gold-ledger__laptop__hover-nav | `footer`[0] | box.y | 1030px | 627px |
| page-gold-ledger__laptop__focus-nav | `body`[0] | height | 1120px | 717px |
| page-gold-ledger__laptop__focus-nav | `h2` | count | 2 | 1 |
| page-gold-ledger__laptop__focus-nav | `button` | count | 15 | 12 |
| page-gold-ledger__laptop__focus-nav | `.panel` | count | 2 | 1 |
| page-gold-ledger__laptop__focus-nav | `footer`[0] | box.y | 1030px | 627px |
| page-silver-ledger__laptop__default | `body`[0] | height | 1249.5px | 717px |
| page-silver-ledger__laptop__default | `h2`[0] | box.y | 618px | 506px |
| page-silver-ledger__laptop__default | `h3` | count | 1 | 0 |
| page-silver-ledger__laptop__default | `button` | count | 17 | 12 |
| page-silver-ledger__laptop__default | `button.primary` | count | 3 | 1 |
| page-silver-ledger__laptop__default | `input` | count | 4 | 0 |
| page-silver-ledger__laptop__default | `select` | count | 1 | 0 |
| page-silver-ledger__laptop__default | `label` | count | 5 | 0 |
| page-silver-ledger__laptop__default | `.panel` | count | 3 | 1 |
| page-silver-ledger__laptop__default | `.badge` | count | 1 | 0 |
| page-silver-ledger__laptop__default | `.stat` | count | 2 | 0 |
| page-silver-ledger__laptop__default | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__laptop__default | `.row` | count | 1 | 0 |
| page-silver-ledger__laptop__default | `footer`[0] | box.y | 1160px | 627px |
| page-silver-ledger__laptop__hover-primary | `body`[0] | height | 1249.5px | 717px |
| page-silver-ledger__laptop__hover-primary | `h2`[0] | box.y | 618px | 506px |
| page-silver-ledger__laptop__hover-primary | `h3` | count | 1 | 0 |
| page-silver-ledger__laptop__hover-primary | `button` | count | 17 | 12 |
| page-silver-ledger__laptop__hover-primary | `button.primary` | count | 3 | 1 |
| page-silver-ledger__laptop__hover-primary | `input` | count | 4 | 0 |
| page-silver-ledger__laptop__hover-primary | `select` | count | 1 | 0 |
| page-silver-ledger__laptop__hover-primary | `label` | count | 5 | 0 |
| page-silver-ledger__laptop__hover-primary | `.panel` | count | 3 | 1 |
| page-silver-ledger__laptop__hover-primary | `.badge` | count | 1 | 0 |
| page-silver-ledger__laptop__hover-primary | `.stat` | count | 2 | 0 |
| page-silver-ledger__laptop__hover-primary | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__laptop__hover-primary | `.row` | count | 1 | 0 |
| page-silver-ledger__laptop__hover-primary | `footer`[0] | box.y | 1160px | 627px |
| page-silver-ledger__laptop__hover-nav | `body`[0] | height | 1249.5px | 717px |
| page-silver-ledger__laptop__hover-nav | `h2`[0] | box.y | 618px | 506px |
| page-silver-ledger__laptop__hover-nav | `h3` | count | 1 | 0 |
| page-silver-ledger__laptop__hover-nav | `button` | count | 17 | 12 |
| page-silver-ledger__laptop__hover-nav | `button.primary` | count | 3 | 1 |
| page-silver-ledger__laptop__hover-nav | `input` | count | 4 | 0 |
| page-silver-ledger__laptop__hover-nav | `select` | count | 1 | 0 |
| page-silver-ledger__laptop__hover-nav | `label` | count | 5 | 0 |
| page-silver-ledger__laptop__hover-nav | `.panel` | count | 3 | 1 |
| page-silver-ledger__laptop__hover-nav | `.badge` | count | 1 | 0 |
| page-silver-ledger__laptop__hover-nav | `.stat` | count | 2 | 0 |
| page-silver-ledger__laptop__hover-nav | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__laptop__hover-nav | `.row` | count | 1 | 0 |
| page-silver-ledger__laptop__hover-nav | `footer`[0] | box.y | 1160px | 627px |
| page-silver-ledger__laptop__focus-nav | `body`[0] | height | 1249.5px | 717px |
| page-silver-ledger__laptop__focus-nav | `h2`[0] | box.y | 618px | 506px |
| page-silver-ledger__laptop__focus-nav | `h3` | count | 1 | 0 |
| page-silver-ledger__laptop__focus-nav | `button` | count | 17 | 12 |
| page-silver-ledger__laptop__focus-nav | `button.primary` | count | 3 | 1 |
| page-silver-ledger__laptop__focus-nav | `input` | count | 4 | 0 |
| page-silver-ledger__laptop__focus-nav | `select` | count | 1 | 0 |
| page-silver-ledger__laptop__focus-nav | `label` | count | 5 | 0 |
| page-silver-ledger__laptop__focus-nav | `.panel` | count | 3 | 1 |
| page-silver-ledger__laptop__focus-nav | `.badge` | count | 1 | 0 |
| page-silver-ledger__laptop__focus-nav | `.stat` | count | 2 | 0 |
| page-silver-ledger__laptop__focus-nav | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__laptop__focus-nav | `.row` | count | 1 | 0 |
| page-silver-ledger__laptop__focus-nav | `footer`[0] | box.y | 1160px | 627px |
| page-reference-rate-pending__laptop__default | `body`[0] | height | 942px | 717px |
| page-reference-rate-pending__laptop__default | `button` | count | 13 | 12 |
| page-reference-rate-pending__laptop__default | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__laptop__default | `input` | count | 2 | 0 |
| page-reference-rate-pending__laptop__default | `label` | count | 2 | 0 |
| page-reference-rate-pending__laptop__default | `.panel`[0] | height | 351.5px | 126.5px |
| page-reference-rate-pending__laptop__default | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__laptop__default | `footer`[0] | box.y | 852px | 627px |
| page-reference-rate-pending__laptop__hover-primary | `body`[0] | height | 942px | 717px |
| page-reference-rate-pending__laptop__hover-primary | `button` | count | 13 | 12 |
| page-reference-rate-pending__laptop__hover-primary | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__laptop__hover-primary | `input` | count | 2 | 0 |
| page-reference-rate-pending__laptop__hover-primary | `label` | count | 2 | 0 |
| page-reference-rate-pending__laptop__hover-primary | `.panel`[0] | height | 351.5px | 126.5px |
| page-reference-rate-pending__laptop__hover-primary | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__laptop__hover-primary | `footer`[0] | box.y | 852px | 627px |
| page-reference-rate-pending__laptop__hover-nav | `body`[0] | height | 942px | 717px |
| page-reference-rate-pending__laptop__hover-nav | `button` | count | 13 | 12 |
| page-reference-rate-pending__laptop__hover-nav | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__laptop__hover-nav | `input` | count | 2 | 0 |
| page-reference-rate-pending__laptop__hover-nav | `label` | count | 2 | 0 |
| page-reference-rate-pending__laptop__hover-nav | `.panel`[0] | height | 351.5px | 126.5px |
| page-reference-rate-pending__laptop__hover-nav | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__laptop__hover-nav | `footer`[0] | box.y | 852px | 627px |
| page-reference-rate-pending__laptop__focus-nav | `body`[0] | height | 942px | 717px |
| page-reference-rate-pending__laptop__focus-nav | `button` | count | 13 | 12 |
| page-reference-rate-pending__laptop__focus-nav | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__laptop__focus-nav | `input` | count | 2 | 0 |
| page-reference-rate-pending__laptop__focus-nav | `label` | count | 2 | 0 |
| page-reference-rate-pending__laptop__focus-nav | `.panel`[0] | height | 351.5px | 126.5px |
| page-reference-rate-pending__laptop__focus-nav | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__laptop__focus-nav | `footer`[0] | box.y | 852px | 627px |
| page-deliveries__laptop__default | `body`[0] | height | 1109.5px | 717px |
| page-deliveries__laptop__default | `h2`[0] | width | 235.688px | 1166px |
| page-deliveries__laptop__default | `h2`[0] | box.y | 610px | 506px |
| page-deliveries__laptop__default | `button` | count | 18 | 12 |
| page-deliveries__laptop__default | `button.primary` | count | 2 | 1 |
| page-deliveries__laptop__default | `input` | count | 1 | 0 |
| page-deliveries__laptop__default | `label` | count | 1 | 0 |
| page-deliveries__laptop__default | `.panel`[0] | height | 430.5px | 126.5px |
| page-deliveries__laptop__default | `.panel`[0] | box.y | 569px | 481px |
| page-deliveries__laptop__default | `.notice` | count | 2 | 1 |
| page-deliveries__laptop__default | `.badge` | count | 1 | 0 |
| page-deliveries__laptop__default | `.row` | count | 1 | 0 |
| page-deliveries__laptop__default | `footer`[0] | box.y | 1020px | 627px |
| page-deliveries__laptop__hover-primary | `body`[0] | height | 1109.5px | 717px |
| page-deliveries__laptop__hover-primary | `h2`[0] | width | 235.688px | 1166px |
| page-deliveries__laptop__hover-primary | `h2`[0] | box.y | 610px | 506px |
| page-deliveries__laptop__hover-primary | `button` | count | 18 | 12 |
| page-deliveries__laptop__hover-primary | `button.primary` | count | 2 | 1 |
| page-deliveries__laptop__hover-primary | `input` | count | 1 | 0 |
| page-deliveries__laptop__hover-primary | `label` | count | 1 | 0 |
| page-deliveries__laptop__hover-primary | `.panel`[0] | height | 430.5px | 126.5px |
| page-deliveries__laptop__hover-primary | `.panel`[0] | box.y | 569px | 481px |
| page-deliveries__laptop__hover-primary | `.notice` | count | 2 | 1 |
| page-deliveries__laptop__hover-primary | `.badge` | count | 1 | 0 |
| page-deliveries__laptop__hover-primary | `.row` | count | 1 | 0 |
| page-deliveries__laptop__hover-primary | `footer`[0] | box.y | 1020px | 627px |
| page-deliveries__laptop__hover-nav | `body`[0] | height | 1109.5px | 717px |
| page-deliveries__laptop__hover-nav | `h2`[0] | width | 235.688px | 1166px |
| page-deliveries__laptop__hover-nav | `h2`[0] | box.y | 610px | 506px |
| page-deliveries__laptop__hover-nav | `button` | count | 18 | 12 |
| page-deliveries__laptop__hover-nav | `button.primary` | count | 2 | 1 |
| page-deliveries__laptop__hover-nav | `input` | count | 1 | 0 |
| page-deliveries__laptop__hover-nav | `label` | count | 1 | 0 |
| page-deliveries__laptop__hover-nav | `.panel`[0] | height | 430.5px | 126.5px |
| page-deliveries__laptop__hover-nav | `.panel`[0] | box.y | 569px | 481px |
| page-deliveries__laptop__hover-nav | `.notice` | count | 2 | 1 |
| page-deliveries__laptop__hover-nav | `.badge` | count | 1 | 0 |
| page-deliveries__laptop__hover-nav | `.row` | count | 1 | 0 |
| page-deliveries__laptop__hover-nav | `footer`[0] | box.y | 1020px | 627px |
| page-deliveries__laptop__focus-nav | `body`[0] | height | 1109.5px | 717px |
| page-deliveries__laptop__focus-nav | `h2`[0] | width | 235.688px | 1166px |
| page-deliveries__laptop__focus-nav | `h2`[0] | box.y | 610px | 506px |
| page-deliveries__laptop__focus-nav | `button` | count | 18 | 12 |
| page-deliveries__laptop__focus-nav | `button.primary` | count | 2 | 1 |
| page-deliveries__laptop__focus-nav | `input` | count | 1 | 0 |
| page-deliveries__laptop__focus-nav | `label` | count | 1 | 0 |
| page-deliveries__laptop__focus-nav | `.panel`[0] | height | 430.5px | 126.5px |
| page-deliveries__laptop__focus-nav | `.panel`[0] | box.y | 569px | 481px |
| page-deliveries__laptop__focus-nav | `.notice` | count | 2 | 1 |
| page-deliveries__laptop__focus-nav | `.badge` | count | 1 | 0 |
| page-deliveries__laptop__focus-nav | `.row` | count | 1 | 0 |
| page-deliveries__laptop__focus-nav | `footer`[0] | box.y | 1020px | 627px |
| page-received-and-due__laptop__default | `body`[0] | height | 1108.5px | 717px |
| page-received-and-due__laptop__default | `h2` | count | 2 | 1 |
| page-received-and-due__laptop__default | `button` | count | 13 | 12 |
| page-received-and-due__laptop__default | `button.primary` | count | 2 | 1 |
| page-received-and-due__laptop__default | `input` | count | 4 | 0 |
| page-received-and-due__laptop__default | `select` | count | 2 | 0 |
| page-received-and-due__laptop__default | `label` | count | 6 | 0 |
| page-received-and-due__laptop__default | `.panel` | count | 2 | 1 |
| page-received-and-due__laptop__default | `.notice` | count | 2 | 1 |
| page-received-and-due__laptop__default | `footer`[0] | box.y | 1019px | 627px |
| page-received-and-due__laptop__hover-primary | `body`[0] | height | 1108.5px | 717px |
| page-received-and-due__laptop__hover-primary | `h2` | count | 2 | 1 |
| page-received-and-due__laptop__hover-primary | `button` | count | 13 | 12 |
| page-received-and-due__laptop__hover-primary | `button.primary` | count | 2 | 1 |
| page-received-and-due__laptop__hover-primary | `input` | count | 4 | 0 |
| page-received-and-due__laptop__hover-primary | `select` | count | 2 | 0 |
| page-received-and-due__laptop__hover-primary | `label` | count | 6 | 0 |
| page-received-and-due__laptop__hover-primary | `.panel` | count | 2 | 1 |
| page-received-and-due__laptop__hover-primary | `.notice` | count | 2 | 1 |
| page-received-and-due__laptop__hover-primary | `footer`[0] | box.y | 1019px | 627px |
| page-received-and-due__laptop__hover-nav | `body`[0] | height | 1108.5px | 717px |
| page-received-and-due__laptop__hover-nav | `h2` | count | 2 | 1 |
| page-received-and-due__laptop__hover-nav | `button` | count | 13 | 12 |
| page-received-and-due__laptop__hover-nav | `button.primary` | count | 2 | 1 |
| page-received-and-due__laptop__hover-nav | `input` | count | 4 | 0 |
| page-received-and-due__laptop__hover-nav | `select` | count | 2 | 0 |
| page-received-and-due__laptop__hover-nav | `label` | count | 6 | 0 |
| page-received-and-due__laptop__hover-nav | `.panel` | count | 2 | 1 |
| page-received-and-due__laptop__hover-nav | `.notice` | count | 2 | 1 |
| page-received-and-due__laptop__hover-nav | `footer`[0] | box.y | 1019px | 627px |
| page-received-and-due__laptop__focus-nav | `body`[0] | height | 1108.5px | 717px |
| page-received-and-due__laptop__focus-nav | `h2` | count | 2 | 1 |
| page-received-and-due__laptop__focus-nav | `button` | count | 13 | 12 |
| page-received-and-due__laptop__focus-nav | `button.primary` | count | 2 | 1 |
| page-received-and-due__laptop__focus-nav | `input` | count | 4 | 0 |
| page-received-and-due__laptop__focus-nav | `select` | count | 2 | 0 |
| page-received-and-due__laptop__focus-nav | `label` | count | 6 | 0 |
| page-received-and-due__laptop__focus-nav | `.panel` | count | 2 | 1 |
| page-received-and-due__laptop__focus-nav | `.notice` | count | 2 | 1 |
| page-received-and-due__laptop__focus-nav | `footer`[0] | box.y | 1019px | 627px |
| page-stock__laptop__default | `body`[0] | height | 1182px | 717px |
| page-stock__laptop__default | `h2` | count | 2 | 1 |
| page-stock__laptop__default | `button` | count | 15 | 12 |
| page-stock__laptop__default | `input` | count | 1 | 0 |
| page-stock__laptop__default | `select` | count | 1 | 0 |
| page-stock__laptop__default | `label` | count | 3 | 0 |
| page-stock__laptop__default | `.panel` | count | 2 | 1 |
| page-stock__laptop__default | `.badge` | count | 1 | 0 |
| page-stock__laptop__default | `.row` | count | 2 | 0 |
| page-stock__laptop__default | `footer`[0] | box.y | 1092px | 627px |
| page-stock__laptop__hover-primary | `body`[0] | height | 1182px | 717px |
| page-stock__laptop__hover-primary | `h2` | count | 2 | 1 |
| page-stock__laptop__hover-primary | `button` | count | 15 | 12 |
| page-stock__laptop__hover-primary | `input` | count | 1 | 0 |
| page-stock__laptop__hover-primary | `select` | count | 1 | 0 |
| page-stock__laptop__hover-primary | `label` | count | 3 | 0 |
| page-stock__laptop__hover-primary | `.panel` | count | 2 | 1 |
| page-stock__laptop__hover-primary | `.badge` | count | 1 | 0 |
| page-stock__laptop__hover-primary | `.row` | count | 2 | 0 |
| page-stock__laptop__hover-primary | `footer`[0] | box.y | 1092px | 627px |
| page-stock__laptop__hover-nav | `body`[0] | height | 1182px | 717px |
| page-stock__laptop__hover-nav | `h2` | count | 2 | 1 |
| page-stock__laptop__hover-nav | `button` | count | 15 | 12 |
| page-stock__laptop__hover-nav | `input` | count | 1 | 0 |
| page-stock__laptop__hover-nav | `select` | count | 1 | 0 |
| page-stock__laptop__hover-nav | `label` | count | 3 | 0 |
| page-stock__laptop__hover-nav | `.panel` | count | 2 | 1 |
| page-stock__laptop__hover-nav | `.badge` | count | 1 | 0 |
| page-stock__laptop__hover-nav | `.row` | count | 2 | 0 |
| page-stock__laptop__hover-nav | `footer`[0] | box.y | 1092px | 627px |
| page-stock__laptop__focus-nav | `body`[0] | height | 1182px | 717px |
| page-stock__laptop__focus-nav | `h2` | count | 2 | 1 |
| page-stock__laptop__focus-nav | `button` | count | 15 | 12 |
| page-stock__laptop__focus-nav | `input` | count | 1 | 0 |
| page-stock__laptop__focus-nav | `select` | count | 1 | 0 |
| page-stock__laptop__focus-nav | `label` | count | 3 | 0 |
| page-stock__laptop__focus-nav | `.panel` | count | 2 | 1 |
| page-stock__laptop__focus-nav | `.badge` | count | 1 | 0 |
| page-stock__laptop__focus-nav | `.row` | count | 2 | 0 |
| page-stock__laptop__focus-nav | `footer`[0] | box.y | 1092px | 627px |
| page-contacts__laptop__default | `body`[0] | height | 1115.5px | 717px |
| page-contacts__laptop__default | `h2` | count | 2 | 1 |
| page-contacts__laptop__default | `button` | count | 14 | 12 |
| page-contacts__laptop__default | `.panel` | count | 2 | 1 |
| page-contacts__laptop__default | `.badge` | count | 1 | 0 |
| page-contacts__laptop__default | `.row` | count | 2 | 0 |
| page-contacts__laptop__default | `footer`[0] | box.y | 1026px | 627px |
| page-contacts__laptop__hover-primary | `body`[0] | height | 1115.5px | 717px |
| page-contacts__laptop__hover-primary | `h2` | count | 2 | 1 |
| page-contacts__laptop__hover-primary | `button` | count | 14 | 12 |
| page-contacts__laptop__hover-primary | `.panel` | count | 2 | 1 |
| page-contacts__laptop__hover-primary | `.badge` | count | 1 | 0 |
| page-contacts__laptop__hover-primary | `.row` | count | 2 | 0 |
| page-contacts__laptop__hover-primary | `footer`[0] | box.y | 1026px | 627px |
| page-contacts__laptop__hover-nav | `body`[0] | height | 1115.5px | 717px |
| page-contacts__laptop__hover-nav | `h2` | count | 2 | 1 |
| page-contacts__laptop__hover-nav | `button` | count | 14 | 12 |
| page-contacts__laptop__hover-nav | `.panel` | count | 2 | 1 |
| page-contacts__laptop__hover-nav | `.badge` | count | 1 | 0 |
| page-contacts__laptop__hover-nav | `.row` | count | 2 | 0 |
| page-contacts__laptop__hover-nav | `footer`[0] | box.y | 1026px | 627px |
| page-contacts__laptop__focus-nav | `body`[0] | height | 1115.5px | 717px |
| page-contacts__laptop__focus-nav | `h2` | count | 2 | 1 |
| page-contacts__laptop__focus-nav | `button` | count | 14 | 12 |
| page-contacts__laptop__focus-nav | `.panel` | count | 2 | 1 |
| page-contacts__laptop__focus-nav | `.badge` | count | 1 | 0 |
| page-contacts__laptop__focus-nav | `.row` | count | 2 | 0 |
| page-contacts__laptop__focus-nav | `footer`[0] | box.y | 1026px | 627px |
| page-activity-history__laptop__default | `body`[0] | height | 1048px | 717px |
| page-activity-history__laptop__default | `button` | count | 13 | 12 |
| page-activity-history__laptop__default | `.panel`[0] | height | 457.5px | 126.5px |
| page-activity-history__laptop__default | `footer`[0] | box.y | 958px | 627px |
| page-activity-history__laptop__hover-primary | `body`[0] | height | 1048px | 717px |
| page-activity-history__laptop__hover-primary | `button` | count | 13 | 12 |
| page-activity-history__laptop__hover-primary | `.panel`[0] | height | 457.5px | 126.5px |
| page-activity-history__laptop__hover-primary | `footer`[0] | box.y | 958px | 627px |
| page-activity-history__laptop__hover-nav | `body`[0] | height | 1048px | 717px |
| page-activity-history__laptop__hover-nav | `button` | count | 13 | 12 |
| page-activity-history__laptop__hover-nav | `.panel`[0] | height | 457.5px | 126.5px |
| page-activity-history__laptop__hover-nav | `footer`[0] | box.y | 958px | 627px |
| page-activity-history__laptop__focus-nav | `body`[0] | height | 1048px | 717px |
| page-activity-history__laptop__focus-nav | `button` | count | 13 | 12 |
| page-activity-history__laptop__focus-nav | `.panel`[0] | height | 457.5px | 126.5px |
| page-activity-history__laptop__focus-nav | `footer`[0] | box.y | 958px | 627px |
| page-settings__laptop__default | `body`[0] | height | 1539.5px | 717px |
| page-settings__laptop__default | `h2` | count | 3 | 1 |
| page-settings__laptop__default | `button` | count | 17 | 12 |
| page-settings__laptop__default | `input` | count | 4 | 0 |
| page-settings__laptop__default | `label` | count | 4 | 0 |
| page-settings__laptop__default | `.panel` | count | 3 | 1 |
| page-settings__laptop__default | `.notice` | count | 2 | 1 |
| page-settings__laptop__default | `footer`[0] | box.y | 1450px | 627px |
| page-settings__laptop__hover-primary | `body`[0] | height | 1539.5px | 717px |
| page-settings__laptop__hover-primary | `h2` | count | 3 | 1 |
| page-settings__laptop__hover-primary | `button` | count | 17 | 12 |
| page-settings__laptop__hover-primary | `input` | count | 4 | 0 |
| page-settings__laptop__hover-primary | `label` | count | 4 | 0 |
| page-settings__laptop__hover-primary | `.panel` | count | 3 | 1 |
| page-settings__laptop__hover-primary | `.notice` | count | 2 | 1 |
| page-settings__laptop__hover-primary | `footer`[0] | box.y | 1450px | 627px |
| page-settings__laptop__hover-nav | `body`[0] | height | 1539.5px | 717px |
| page-settings__laptop__hover-nav | `h2` | count | 3 | 1 |
| page-settings__laptop__hover-nav | `button` | count | 17 | 12 |
| page-settings__laptop__hover-nav | `input` | count | 4 | 0 |
| page-settings__laptop__hover-nav | `label` | count | 4 | 0 |
| page-settings__laptop__hover-nav | `.panel` | count | 3 | 1 |
| page-settings__laptop__hover-nav | `.notice` | count | 2 | 1 |
| page-settings__laptop__hover-nav | `footer`[0] | box.y | 1450px | 627px |
| page-settings__laptop__focus-nav | `body`[0] | height | 1539.5px | 717px |
| page-settings__laptop__focus-nav | `h2` | count | 3 | 1 |
| page-settings__laptop__focus-nav | `button` | count | 17 | 12 |
| page-settings__laptop__focus-nav | `input` | count | 4 | 0 |
| page-settings__laptop__focus-nav | `label` | count | 4 | 0 |
| page-settings__laptop__focus-nav | `.panel` | count | 3 | 1 |
| page-settings__laptop__focus-nav | `.notice` | count | 2 | 1 |
| page-settings__laptop__focus-nav | `footer`[0] | box.y | 1450px | 627px |
| dialogs__laptop__new-booking | `h2` | count | 3 | 2 |
| dialogs__laptop__new-booking | `button` | count | 18 | 16 |
| dialogs__laptop__new-booking | `button.primary` | count | 2 | 1 |
| dialogs__laptop__new-booking | `input` | count | 4 | 0 |
| dialogs__laptop__new-booking | `select` | count | 6 | 0 |
| dialogs__laptop__new-booking | `label` | count | 11 | 0 |
| dialogs__laptop__new-booking | `.notice` | count | 2 | 1 |
| dialogs__laptop__new-booking | `dialog`[0] | margin-top | 45px | auto |
| dialogs__laptop__new-booking | `dialog`[0] | margin-right | 300px | auto |
| dialogs__laptop__new-booking | `dialog`[0] | margin-bottom | 45px | auto |
| dialogs__laptop__new-booking | `dialog`[0] | margin-left | 300px | auto |
| dialogs__laptop__new-booking | `dialog`[0] | width | 680px | calc(100% - 32px) |
| dialogs__laptop__new-booking | `dialog`[0] | height | 810px | fit-content |
| dialogs__laptop__new-booking | `dialog`[0] | box.x | 300px | 0px |
| dialogs__laptop__new-booking | `dialog`[0] | box.y | 45px | 0px |
| page-today__tablet-l__default | `body`[0] | height | 1122px | 709px |
| page-today__tablet-l__default | `h2`[0] | box.y | 590px | 502px |
| page-today__tablet-l__default | `button` | count | 13 | 12 |
| page-today__tablet-l__default | `input` | count | 1 | 0 |
| page-today__tablet-l__default | `label` | count | 1 | 0 |
| page-today__tablet-l__default | `.panel`[0] | height | 407px | 126.5px |
| page-today__tablet-l__default | `.panel`[0] | box.y | 565px | 477px |
| page-today__tablet-l__default | `.badge` | count | 2 | 0 |
| page-today__tablet-l__default | `.row` | count | 4 | 0 |
| page-today__tablet-l__default | `footer`[0] | box.y | 1036px | 623px |
| page-today__tablet-l__hover-primary | `body`[0] | height | 1122px | 709px |
| page-today__tablet-l__hover-primary | `h2`[0] | box.y | 590px | 502px |
| page-today__tablet-l__hover-primary | `button` | count | 13 | 12 |
| page-today__tablet-l__hover-primary | `input` | count | 1 | 0 |
| page-today__tablet-l__hover-primary | `label` | count | 1 | 0 |
| page-today__tablet-l__hover-primary | `.panel`[0] | height | 407px | 126.5px |
| page-today__tablet-l__hover-primary | `.panel`[0] | box.y | 565px | 477px |
| page-today__tablet-l__hover-primary | `.badge` | count | 2 | 0 |
| page-today__tablet-l__hover-primary | `.row` | count | 4 | 0 |
| page-today__tablet-l__hover-primary | `footer`[0] | box.y | 1036px | 623px |
| page-today__tablet-l__hover-nav | `body`[0] | height | 1122px | 709px |
| page-today__tablet-l__hover-nav | `h2`[0] | box.y | 590px | 502px |
| page-today__tablet-l__hover-nav | `button` | count | 13 | 12 |
| page-today__tablet-l__hover-nav | `input` | count | 1 | 0 |
| page-today__tablet-l__hover-nav | `label` | count | 1 | 0 |
| page-today__tablet-l__hover-nav | `.panel`[0] | height | 407px | 126.5px |
| page-today__tablet-l__hover-nav | `.panel`[0] | box.y | 565px | 477px |
| page-today__tablet-l__hover-nav | `.badge` | count | 2 | 0 |
| page-today__tablet-l__hover-nav | `.row` | count | 4 | 0 |
| page-today__tablet-l__hover-nav | `footer`[0] | box.y | 1036px | 623px |
| page-today__tablet-l__focus-nav | `body`[0] | height | 1122px | 709px |
| page-today__tablet-l__focus-nav | `h2`[0] | box.y | 590px | 502px |
| page-today__tablet-l__focus-nav | `button` | count | 13 | 12 |
| page-today__tablet-l__focus-nav | `input` | count | 1 | 0 |
| page-today__tablet-l__focus-nav | `label` | count | 1 | 0 |
| page-today__tablet-l__focus-nav | `.panel`[0] | height | 407px | 126.5px |
| page-today__tablet-l__focus-nav | `.panel`[0] | box.y | 565px | 477px |
| page-today__tablet-l__focus-nav | `.badge` | count | 2 | 0 |
| page-today__tablet-l__focus-nav | `.row` | count | 4 | 0 |
| page-today__tablet-l__focus-nav | `footer`[0] | box.y | 1036px | 623px |
| page-gold-ledger__tablet-l__default | `body`[0] | height | 1189px | 709px |
| page-gold-ledger__tablet-l__default | `h2` | count | 2 | 1 |
| page-gold-ledger__tablet-l__default | `button` | count | 15 | 12 |
| page-gold-ledger__tablet-l__default | `.panel` | count | 2 | 1 |
| page-gold-ledger__tablet-l__default | `footer`[0] | box.y | 1103px | 623px |
| page-gold-ledger__tablet-l__hover-primary | `body`[0] | height | 1189px | 709px |
| page-gold-ledger__tablet-l__hover-primary | `h2` | count | 2 | 1 |
| page-gold-ledger__tablet-l__hover-primary | `button` | count | 15 | 12 |
| page-gold-ledger__tablet-l__hover-primary | `.panel` | count | 2 | 1 |
| page-gold-ledger__tablet-l__hover-primary | `footer`[0] | box.y | 1103px | 623px |
| page-gold-ledger__tablet-l__hover-nav | `body`[0] | height | 1189px | 709px |
| page-gold-ledger__tablet-l__hover-nav | `h2` | count | 2 | 1 |
| page-gold-ledger__tablet-l__hover-nav | `button` | count | 15 | 12 |
| page-gold-ledger__tablet-l__hover-nav | `.panel` | count | 2 | 1 |
| page-gold-ledger__tablet-l__hover-nav | `footer`[0] | box.y | 1103px | 623px |
| page-gold-ledger__tablet-l__focus-nav | `body`[0] | height | 1189px | 709px |
| page-gold-ledger__tablet-l__focus-nav | `h2` | count | 2 | 1 |
| page-gold-ledger__tablet-l__focus-nav | `button` | count | 15 | 12 |
| page-gold-ledger__tablet-l__focus-nav | `.panel` | count | 2 | 1 |
| page-gold-ledger__tablet-l__focus-nav | `footer`[0] | box.y | 1103px | 623px |
| page-silver-ledger__tablet-l__default | `body`[0] | height | 1318.5px | 709px |
| page-silver-ledger__tablet-l__default | `h2`[0] | box.y | 614px | 502px |
| page-silver-ledger__tablet-l__default | `h3` | count | 1 | 0 |
| page-silver-ledger__tablet-l__default | `button` | count | 17 | 12 |
| page-silver-ledger__tablet-l__default | `button.primary` | count | 3 | 1 |
| page-silver-ledger__tablet-l__default | `input` | count | 4 | 0 |
| page-silver-ledger__tablet-l__default | `select` | count | 1 | 0 |
| page-silver-ledger__tablet-l__default | `label` | count | 5 | 0 |
| page-silver-ledger__tablet-l__default | `.panel` | count | 3 | 1 |
| page-silver-ledger__tablet-l__default | `.badge` | count | 1 | 0 |
| page-silver-ledger__tablet-l__default | `.stat` | count | 2 | 0 |
| page-silver-ledger__tablet-l__default | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__tablet-l__default | `.row` | count | 1 | 0 |
| page-silver-ledger__tablet-l__default | `footer`[0] | box.y | 1233px | 623px |
| page-silver-ledger__tablet-l__hover-primary | `body`[0] | height | 1318.5px | 709px |
| page-silver-ledger__tablet-l__hover-primary | `h2`[0] | box.y | 614px | 502px |
| page-silver-ledger__tablet-l__hover-primary | `h3` | count | 1 | 0 |
| page-silver-ledger__tablet-l__hover-primary | `button` | count | 17 | 12 |
| page-silver-ledger__tablet-l__hover-primary | `button.primary` | count | 3 | 1 |
| page-silver-ledger__tablet-l__hover-primary | `input` | count | 4 | 0 |
| page-silver-ledger__tablet-l__hover-primary | `select` | count | 1 | 0 |
| page-silver-ledger__tablet-l__hover-primary | `label` | count | 5 | 0 |
| page-silver-ledger__tablet-l__hover-primary | `.panel` | count | 3 | 1 |
| page-silver-ledger__tablet-l__hover-primary | `.badge` | count | 1 | 0 |
| page-silver-ledger__tablet-l__hover-primary | `.stat` | count | 2 | 0 |
| page-silver-ledger__tablet-l__hover-primary | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__tablet-l__hover-primary | `.row` | count | 1 | 0 |
| page-silver-ledger__tablet-l__hover-primary | `footer`[0] | box.y | 1233px | 623px |
| page-silver-ledger__tablet-l__hover-nav | `body`[0] | height | 1318.5px | 709px |
| page-silver-ledger__tablet-l__hover-nav | `h2`[0] | box.y | 614px | 502px |
| page-silver-ledger__tablet-l__hover-nav | `h3` | count | 1 | 0 |
| page-silver-ledger__tablet-l__hover-nav | `button` | count | 17 | 12 |
| page-silver-ledger__tablet-l__hover-nav | `button.primary` | count | 3 | 1 |
| page-silver-ledger__tablet-l__hover-nav | `input` | count | 4 | 0 |
| page-silver-ledger__tablet-l__hover-nav | `select` | count | 1 | 0 |
| page-silver-ledger__tablet-l__hover-nav | `label` | count | 5 | 0 |
| page-silver-ledger__tablet-l__hover-nav | `.panel` | count | 3 | 1 |
| page-silver-ledger__tablet-l__hover-nav | `.badge` | count | 1 | 0 |
| page-silver-ledger__tablet-l__hover-nav | `.stat` | count | 2 | 0 |
| page-silver-ledger__tablet-l__hover-nav | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__tablet-l__hover-nav | `.row` | count | 1 | 0 |
| page-silver-ledger__tablet-l__hover-nav | `footer`[0] | box.y | 1233px | 623px |
| page-silver-ledger__tablet-l__focus-nav | `body`[0] | height | 1318.5px | 709px |
| page-silver-ledger__tablet-l__focus-nav | `h2`[0] | box.y | 614px | 502px |
| page-silver-ledger__tablet-l__focus-nav | `h3` | count | 1 | 0 |
| page-silver-ledger__tablet-l__focus-nav | `button` | count | 17 | 12 |
| page-silver-ledger__tablet-l__focus-nav | `button.primary` | count | 3 | 1 |
| page-silver-ledger__tablet-l__focus-nav | `input` | count | 4 | 0 |
| page-silver-ledger__tablet-l__focus-nav | `select` | count | 1 | 0 |
| page-silver-ledger__tablet-l__focus-nav | `label` | count | 5 | 0 |
| page-silver-ledger__tablet-l__focus-nav | `.panel` | count | 3 | 1 |
| page-silver-ledger__tablet-l__focus-nav | `.badge` | count | 1 | 0 |
| page-silver-ledger__tablet-l__focus-nav | `.stat` | count | 2 | 0 |
| page-silver-ledger__tablet-l__focus-nav | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__tablet-l__focus-nav | `.row` | count | 1 | 0 |
| page-silver-ledger__tablet-l__focus-nav | `footer`[0] | box.y | 1233px | 623px |
| page-reference-rate-pending__tablet-l__default | `body`[0] | height | 934px | 709px |
| page-reference-rate-pending__tablet-l__default | `button` | count | 13 | 12 |
| page-reference-rate-pending__tablet-l__default | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__tablet-l__default | `input` | count | 2 | 0 |
| page-reference-rate-pending__tablet-l__default | `label` | count | 2 | 0 |
| page-reference-rate-pending__tablet-l__default | `.panel`[0] | height | 351.5px | 126.5px |
| page-reference-rate-pending__tablet-l__default | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__tablet-l__default | `footer`[0] | box.y | 848px | 623px |
| page-reference-rate-pending__tablet-l__hover-primary | `body`[0] | height | 934px | 709px |
| page-reference-rate-pending__tablet-l__hover-primary | `button` | count | 13 | 12 |
| page-reference-rate-pending__tablet-l__hover-primary | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__tablet-l__hover-primary | `input` | count | 2 | 0 |
| page-reference-rate-pending__tablet-l__hover-primary | `label` | count | 2 | 0 |
| page-reference-rate-pending__tablet-l__hover-primary | `.panel`[0] | height | 351.5px | 126.5px |
| page-reference-rate-pending__tablet-l__hover-primary | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__tablet-l__hover-primary | `footer`[0] | box.y | 848px | 623px |
| page-reference-rate-pending__tablet-l__hover-nav | `body`[0] | height | 934px | 709px |
| page-reference-rate-pending__tablet-l__hover-nav | `button` | count | 13 | 12 |
| page-reference-rate-pending__tablet-l__hover-nav | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__tablet-l__hover-nav | `input` | count | 2 | 0 |
| page-reference-rate-pending__tablet-l__hover-nav | `label` | count | 2 | 0 |
| page-reference-rate-pending__tablet-l__hover-nav | `.panel`[0] | height | 351.5px | 126.5px |
| page-reference-rate-pending__tablet-l__hover-nav | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__tablet-l__hover-nav | `footer`[0] | box.y | 848px | 623px |
| page-reference-rate-pending__tablet-l__focus-nav | `body`[0] | height | 934px | 709px |
| page-reference-rate-pending__tablet-l__focus-nav | `button` | count | 13 | 12 |
| page-reference-rate-pending__tablet-l__focus-nav | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__tablet-l__focus-nav | `input` | count | 2 | 0 |
| page-reference-rate-pending__tablet-l__focus-nav | `label` | count | 2 | 0 |
| page-reference-rate-pending__tablet-l__focus-nav | `.panel`[0] | height | 351.5px | 126.5px |
| page-reference-rate-pending__tablet-l__focus-nav | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__tablet-l__focus-nav | `footer`[0] | box.y | 848px | 623px |
| page-deliveries__tablet-l__default | `body`[0] | height | 1272.5px | 709px |
| page-deliveries__tablet-l__default | `h2`[0] | width | 235.688px | 810px |
| page-deliveries__tablet-l__default | `h2`[0] | box.y | 606px | 502px |
| page-deliveries__tablet-l__default | `button` | count | 18 | 12 |
| page-deliveries__tablet-l__default | `button.primary` | count | 2 | 1 |
| page-deliveries__tablet-l__default | `input` | count | 1 | 0 |
| page-deliveries__tablet-l__default | `label` | count | 1 | 0 |
| page-deliveries__tablet-l__default | `.panel`[0] | height | 601.5px | 126.5px |
| page-deliveries__tablet-l__default | `.panel`[0] | box.y | 565px | 477px |
| page-deliveries__tablet-l__default | `.notice` | count | 2 | 1 |
| page-deliveries__tablet-l__default | `.badge` | count | 1 | 0 |
| page-deliveries__tablet-l__default | `.row` | count | 1 | 0 |
| page-deliveries__tablet-l__default | `footer`[0] | box.y | 1187px | 623px |
| page-deliveries__tablet-l__hover-primary | `body`[0] | height | 1272.5px | 709px |
| page-deliveries__tablet-l__hover-primary | `h2`[0] | width | 235.688px | 810px |
| page-deliveries__tablet-l__hover-primary | `h2`[0] | box.y | 606px | 502px |
| page-deliveries__tablet-l__hover-primary | `button` | count | 18 | 12 |
| page-deliveries__tablet-l__hover-primary | `button.primary` | count | 2 | 1 |
| page-deliveries__tablet-l__hover-primary | `input` | count | 1 | 0 |
| page-deliveries__tablet-l__hover-primary | `label` | count | 1 | 0 |
| page-deliveries__tablet-l__hover-primary | `.panel`[0] | height | 601.5px | 126.5px |
| page-deliveries__tablet-l__hover-primary | `.panel`[0] | box.y | 565px | 477px |
| page-deliveries__tablet-l__hover-primary | `.notice` | count | 2 | 1 |
| page-deliveries__tablet-l__hover-primary | `.badge` | count | 1 | 0 |
| page-deliveries__tablet-l__hover-primary | `.row` | count | 1 | 0 |
| page-deliveries__tablet-l__hover-primary | `footer`[0] | box.y | 1187px | 623px |
| page-deliveries__tablet-l__hover-nav | `body`[0] | height | 1272.5px | 709px |
| page-deliveries__tablet-l__hover-nav | `h2`[0] | width | 235.688px | 810px |
| page-deliveries__tablet-l__hover-nav | `h2`[0] | box.y | 606px | 502px |
| page-deliveries__tablet-l__hover-nav | `button` | count | 18 | 12 |
| page-deliveries__tablet-l__hover-nav | `button.primary` | count | 2 | 1 |
| page-deliveries__tablet-l__hover-nav | `input` | count | 1 | 0 |
| page-deliveries__tablet-l__hover-nav | `label` | count | 1 | 0 |
| page-deliveries__tablet-l__hover-nav | `.panel`[0] | height | 601.5px | 126.5px |
| page-deliveries__tablet-l__hover-nav | `.panel`[0] | box.y | 565px | 477px |
| page-deliveries__tablet-l__hover-nav | `.notice` | count | 2 | 1 |
| page-deliveries__tablet-l__hover-nav | `.badge` | count | 1 | 0 |
| page-deliveries__tablet-l__hover-nav | `.row` | count | 1 | 0 |
| page-deliveries__tablet-l__hover-nav | `footer`[0] | box.y | 1187px | 623px |
| page-deliveries__tablet-l__focus-nav | `body`[0] | height | 1272.5px | 709px |
| page-deliveries__tablet-l__focus-nav | `h2`[0] | width | 235.688px | 810px |
| page-deliveries__tablet-l__focus-nav | `h2`[0] | box.y | 606px | 502px |
| page-deliveries__tablet-l__focus-nav | `button` | count | 18 | 12 |
| page-deliveries__tablet-l__focus-nav | `button.primary` | count | 2 | 1 |
| page-deliveries__tablet-l__focus-nav | `input` | count | 1 | 0 |
| page-deliveries__tablet-l__focus-nav | `label` | count | 1 | 0 |
| page-deliveries__tablet-l__focus-nav | `.panel`[0] | height | 601.5px | 126.5px |
| page-deliveries__tablet-l__focus-nav | `.panel`[0] | box.y | 565px | 477px |
| page-deliveries__tablet-l__focus-nav | `.notice` | count | 2 | 1 |
| page-deliveries__tablet-l__focus-nav | `.badge` | count | 1 | 0 |
| page-deliveries__tablet-l__focus-nav | `.row` | count | 1 | 0 |
| page-deliveries__tablet-l__focus-nav | `footer`[0] | box.y | 1187px | 623px |
| page-received-and-due__tablet-l__default | `body`[0] | height | 1473.5px | 709px |
| page-received-and-due__tablet-l__default | `h2` | count | 2 | 1 |
| page-received-and-due__tablet-l__default | `button` | count | 13 | 12 |
| page-received-and-due__tablet-l__default | `button.primary` | count | 2 | 1 |
| page-received-and-due__tablet-l__default | `input` | count | 4 | 0 |
| page-received-and-due__tablet-l__default | `select` | count | 2 | 0 |
| page-received-and-due__tablet-l__default | `label` | count | 6 | 0 |
| page-received-and-due__tablet-l__default | `.panel` | count | 2 | 1 |
| page-received-and-due__tablet-l__default | `.notice` | count | 2 | 1 |
| page-received-and-due__tablet-l__default | `footer`[0] | box.y | 1388px | 623px |
| page-received-and-due__tablet-l__hover-primary | `body`[0] | height | 1473.5px | 709px |
| page-received-and-due__tablet-l__hover-primary | `h2` | count | 2 | 1 |
| page-received-and-due__tablet-l__hover-primary | `button` | count | 13 | 12 |
| page-received-and-due__tablet-l__hover-primary | `button.primary` | count | 2 | 1 |
| page-received-and-due__tablet-l__hover-primary | `input` | count | 4 | 0 |
| page-received-and-due__tablet-l__hover-primary | `select` | count | 2 | 0 |
| page-received-and-due__tablet-l__hover-primary | `label` | count | 6 | 0 |
| page-received-and-due__tablet-l__hover-primary | `.panel` | count | 2 | 1 |
| page-received-and-due__tablet-l__hover-primary | `.notice` | count | 2 | 1 |
| page-received-and-due__tablet-l__hover-primary | `footer`[0] | box.y | 1388px | 623px |
| page-received-and-due__tablet-l__hover-nav | `body`[0] | height | 1473.5px | 709px |
| page-received-and-due__tablet-l__hover-nav | `h2` | count | 2 | 1 |
| page-received-and-due__tablet-l__hover-nav | `button` | count | 13 | 12 |
| page-received-and-due__tablet-l__hover-nav | `button.primary` | count | 2 | 1 |
| page-received-and-due__tablet-l__hover-nav | `input` | count | 4 | 0 |
| page-received-and-due__tablet-l__hover-nav | `select` | count | 2 | 0 |
| page-received-and-due__tablet-l__hover-nav | `label` | count | 6 | 0 |
| page-received-and-due__tablet-l__hover-nav | `.panel` | count | 2 | 1 |
| page-received-and-due__tablet-l__hover-nav | `.notice` | count | 2 | 1 |
| page-received-and-due__tablet-l__hover-nav | `footer`[0] | box.y | 1388px | 623px |
| page-received-and-due__tablet-l__focus-nav | `body`[0] | height | 1473.5px | 709px |
| page-received-and-due__tablet-l__focus-nav | `h2` | count | 2 | 1 |
| page-received-and-due__tablet-l__focus-nav | `button` | count | 13 | 12 |
| page-received-and-due__tablet-l__focus-nav | `button.primary` | count | 2 | 1 |
| page-received-and-due__tablet-l__focus-nav | `input` | count | 4 | 0 |
| page-received-and-due__tablet-l__focus-nav | `select` | count | 2 | 0 |
| page-received-and-due__tablet-l__focus-nav | `label` | count | 6 | 0 |
| page-received-and-due__tablet-l__focus-nav | `.panel` | count | 2 | 1 |
| page-received-and-due__tablet-l__focus-nav | `.notice` | count | 2 | 1 |
| page-received-and-due__tablet-l__focus-nav | `footer`[0] | box.y | 1388px | 623px |
| page-stock__tablet-l__default | `body`[0] | height | 1460px | 709px |
| page-stock__tablet-l__default | `h2` | count | 2 | 1 |
| page-stock__tablet-l__default | `button` | count | 15 | 12 |
| page-stock__tablet-l__default | `input` | count | 1 | 0 |
| page-stock__tablet-l__default | `select` | count | 1 | 0 |
| page-stock__tablet-l__default | `label` | count | 3 | 0 |
| page-stock__tablet-l__default | `.panel` | count | 2 | 1 |
| page-stock__tablet-l__default | `.badge` | count | 1 | 0 |
| page-stock__tablet-l__default | `.row` | count | 2 | 0 |
| page-stock__tablet-l__default | `footer`[0] | box.y | 1374px | 623px |
| page-stock__tablet-l__hover-primary | `body`[0] | height | 1460px | 709px |
| page-stock__tablet-l__hover-primary | `h2` | count | 2 | 1 |
| page-stock__tablet-l__hover-primary | `button` | count | 15 | 12 |
| page-stock__tablet-l__hover-primary | `input` | count | 1 | 0 |
| page-stock__tablet-l__hover-primary | `select` | count | 1 | 0 |
| page-stock__tablet-l__hover-primary | `label` | count | 3 | 0 |
| page-stock__tablet-l__hover-primary | `.panel` | count | 2 | 1 |
| page-stock__tablet-l__hover-primary | `.badge` | count | 1 | 0 |
| page-stock__tablet-l__hover-primary | `.row` | count | 2 | 0 |
| page-stock__tablet-l__hover-primary | `footer`[0] | box.y | 1374px | 623px |
| page-stock__tablet-l__hover-nav | `body`[0] | height | 1460px | 709px |
| page-stock__tablet-l__hover-nav | `h2` | count | 2 | 1 |
| page-stock__tablet-l__hover-nav | `button` | count | 15 | 12 |
| page-stock__tablet-l__hover-nav | `input` | count | 1 | 0 |
| page-stock__tablet-l__hover-nav | `select` | count | 1 | 0 |
| page-stock__tablet-l__hover-nav | `label` | count | 3 | 0 |
| page-stock__tablet-l__hover-nav | `.panel` | count | 2 | 1 |
| page-stock__tablet-l__hover-nav | `.badge` | count | 1 | 0 |
| page-stock__tablet-l__hover-nav | `.row` | count | 2 | 0 |
| page-stock__tablet-l__hover-nav | `footer`[0] | box.y | 1374px | 623px |
| page-stock__tablet-l__focus-nav | `body`[0] | height | 1460px | 709px |
| page-stock__tablet-l__focus-nav | `h2` | count | 2 | 1 |
| page-stock__tablet-l__focus-nav | `button` | count | 15 | 12 |
| page-stock__tablet-l__focus-nav | `input` | count | 1 | 0 |
| page-stock__tablet-l__focus-nav | `select` | count | 1 | 0 |
| page-stock__tablet-l__focus-nav | `label` | count | 3 | 0 |
| page-stock__tablet-l__focus-nav | `.panel` | count | 2 | 1 |
| page-stock__tablet-l__focus-nav | `.badge` | count | 1 | 0 |
| page-stock__tablet-l__focus-nav | `.row` | count | 2 | 0 |
| page-stock__tablet-l__focus-nav | `footer`[0] | box.y | 1374px | 623px |
| page-contacts__tablet-l__default | `body`[0] | height | 1107.5px | 709px |
| page-contacts__tablet-l__default | `h2` | count | 2 | 1 |
| page-contacts__tablet-l__default | `button` | count | 14 | 12 |
| page-contacts__tablet-l__default | `.panel` | count | 2 | 1 |
| page-contacts__tablet-l__default | `.badge` | count | 1 | 0 |
| page-contacts__tablet-l__default | `.row` | count | 2 | 0 |
| page-contacts__tablet-l__default | `footer`[0] | box.y | 1022px | 623px |
| page-contacts__tablet-l__hover-primary | `body`[0] | height | 1107.5px | 709px |
| page-contacts__tablet-l__hover-primary | `h2` | count | 2 | 1 |
| page-contacts__tablet-l__hover-primary | `button` | count | 14 | 12 |
| page-contacts__tablet-l__hover-primary | `.panel` | count | 2 | 1 |
| page-contacts__tablet-l__hover-primary | `.badge` | count | 1 | 0 |
| page-contacts__tablet-l__hover-primary | `.row` | count | 2 | 0 |
| page-contacts__tablet-l__hover-primary | `footer`[0] | box.y | 1022px | 623px |
| page-contacts__tablet-l__hover-nav | `body`[0] | height | 1107.5px | 709px |
| page-contacts__tablet-l__hover-nav | `h2` | count | 2 | 1 |
| page-contacts__tablet-l__hover-nav | `button` | count | 14 | 12 |
| page-contacts__tablet-l__hover-nav | `.panel` | count | 2 | 1 |
| page-contacts__tablet-l__hover-nav | `.badge` | count | 1 | 0 |
| page-contacts__tablet-l__hover-nav | `.row` | count | 2 | 0 |
| page-contacts__tablet-l__hover-nav | `footer`[0] | box.y | 1022px | 623px |
| page-contacts__tablet-l__focus-nav | `body`[0] | height | 1107.5px | 709px |
| page-contacts__tablet-l__focus-nav | `h2` | count | 2 | 1 |
| page-contacts__tablet-l__focus-nav | `button` | count | 14 | 12 |
| page-contacts__tablet-l__focus-nav | `.panel` | count | 2 | 1 |
| page-contacts__tablet-l__focus-nav | `.badge` | count | 1 | 0 |
| page-contacts__tablet-l__focus-nav | `.row` | count | 2 | 0 |
| page-contacts__tablet-l__focus-nav | `footer`[0] | box.y | 1022px | 623px |
| page-activity-history__tablet-l__default | `body`[0] | height | 1059.5px | 709px |
| page-activity-history__tablet-l__default | `button` | count | 13 | 12 |
| page-activity-history__tablet-l__default | `.panel`[0] | height | 477px | 126.5px |
| page-activity-history__tablet-l__default | `footer`[0] | box.y | 974px | 623px |
| page-activity-history__tablet-l__hover-primary | `body`[0] | height | 1059.5px | 709px |
| page-activity-history__tablet-l__hover-primary | `button` | count | 13 | 12 |
| page-activity-history__tablet-l__hover-primary | `.panel`[0] | height | 477px | 126.5px |
| page-activity-history__tablet-l__hover-primary | `footer`[0] | box.y | 974px | 623px |
| page-activity-history__tablet-l__hover-nav | `body`[0] | height | 1059.5px | 709px |
| page-activity-history__tablet-l__hover-nav | `button` | count | 13 | 12 |
| page-activity-history__tablet-l__hover-nav | `.panel`[0] | height | 477px | 126.5px |
| page-activity-history__tablet-l__hover-nav | `footer`[0] | box.y | 974px | 623px |
| page-activity-history__tablet-l__focus-nav | `body`[0] | height | 1059.5px | 709px |
| page-activity-history__tablet-l__focus-nav | `button` | count | 13 | 12 |
| page-activity-history__tablet-l__focus-nav | `.panel`[0] | height | 477px | 126.5px |
| page-activity-history__tablet-l__focus-nav | `footer`[0] | box.y | 974px | 623px |
| page-settings__tablet-l__default | `body`[0] | height | 1554px | 709px |
| page-settings__tablet-l__default | `h2` | count | 3 | 1 |
| page-settings__tablet-l__default | `button` | count | 17 | 12 |
| page-settings__tablet-l__default | `input` | count | 4 | 0 |
| page-settings__tablet-l__default | `label` | count | 4 | 0 |
| page-settings__tablet-l__default | `.panel` | count | 3 | 1 |
| page-settings__tablet-l__default | `.notice` | count | 2 | 1 |
| page-settings__tablet-l__default | `footer`[0] | box.y | 1468px | 623px |
| page-settings__tablet-l__hover-primary | `body`[0] | height | 1554px | 709px |
| page-settings__tablet-l__hover-primary | `h2` | count | 3 | 1 |
| page-settings__tablet-l__hover-primary | `button` | count | 17 | 12 |
| page-settings__tablet-l__hover-primary | `input` | count | 4 | 0 |
| page-settings__tablet-l__hover-primary | `label` | count | 4 | 0 |
| page-settings__tablet-l__hover-primary | `.panel` | count | 3 | 1 |
| page-settings__tablet-l__hover-primary | `.notice` | count | 2 | 1 |
| page-settings__tablet-l__hover-primary | `footer`[0] | box.y | 1468px | 623px |
| page-settings__tablet-l__hover-nav | `body`[0] | height | 1554px | 709px |
| page-settings__tablet-l__hover-nav | `h2` | count | 3 | 1 |
| page-settings__tablet-l__hover-nav | `button` | count | 17 | 12 |
| page-settings__tablet-l__hover-nav | `input` | count | 4 | 0 |
| page-settings__tablet-l__hover-nav | `label` | count | 4 | 0 |
| page-settings__tablet-l__hover-nav | `.panel` | count | 3 | 1 |
| page-settings__tablet-l__hover-nav | `.notice` | count | 2 | 1 |
| page-settings__tablet-l__hover-nav | `footer`[0] | box.y | 1468px | 623px |
| page-settings__tablet-l__focus-nav | `body`[0] | height | 1554px | 709px |
| page-settings__tablet-l__focus-nav | `h2` | count | 3 | 1 |
| page-settings__tablet-l__focus-nav | `button` | count | 17 | 12 |
| page-settings__tablet-l__focus-nav | `input` | count | 4 | 0 |
| page-settings__tablet-l__focus-nav | `label` | count | 4 | 0 |
| page-settings__tablet-l__focus-nav | `.panel` | count | 3 | 1 |
| page-settings__tablet-l__focus-nav | `.notice` | count | 2 | 1 |
| page-settings__tablet-l__focus-nav | `footer`[0] | box.y | 1468px | 623px |
| dialogs__tablet-l__new-booking | `h2` | count | 3 | 2 |
| dialogs__tablet-l__new-booking | `button` | count | 18 | 16 |
| dialogs__tablet-l__new-booking | `button.primary` | count | 2 | 1 |
| dialogs__tablet-l__new-booking | `input` | count | 4 | 0 |
| dialogs__tablet-l__new-booking | `select` | count | 6 | 0 |
| dialogs__tablet-l__new-booking | `label` | count | 11 | 0 |
| dialogs__tablet-l__new-booking | `.notice` | count | 2 | 1 |
| dialogs__tablet-l__new-booking | `dialog`[0] | margin-top | 45px | auto |
| dialogs__tablet-l__new-booking | `dialog`[0] | margin-right | 110px | auto |
| dialogs__tablet-l__new-booking | `dialog`[0] | margin-bottom | 45px | auto |
| dialogs__tablet-l__new-booking | `dialog`[0] | margin-left | 110px | auto |
| dialogs__tablet-l__new-booking | `dialog`[0] | width | 680px | calc(100% - 32px) |
| dialogs__tablet-l__new-booking | `dialog`[0] | height | 810px | fit-content |
| dialogs__tablet-l__new-booking | `dialog`[0] | box.x | 110px | 0px |
| dialogs__tablet-l__new-booking | `dialog`[0] | box.y | 45px | 0px |
| page-today__tablet__default | `body`[0] | height | 1170px | 757px |
| page-today__tablet__default | `h2`[0] | box.y | 638px | 550px |
| page-today__tablet__default | `button` | count | 13 | 12 |
| page-today__tablet__default | `input` | count | 1 | 0 |
| page-today__tablet__default | `label` | count | 1 | 0 |
| page-today__tablet__default | `.panel`[0] | height | 407px | 126.5px |
| page-today__tablet__default | `.panel`[0] | box.y | 613px | 525px |
| page-today__tablet__default | `.badge` | count | 2 | 0 |
| page-today__tablet__default | `.row` | count | 4 | 0 |
| page-today__tablet__default | `footer`[0] | box.y | 1084px | 671px |
| page-today__tablet__hover-primary | `body`[0] | height | 1170px | 757px |
| page-today__tablet__hover-primary | `h2`[0] | box.y | 638px | 550px |
| page-today__tablet__hover-primary | `button` | count | 13 | 12 |
| page-today__tablet__hover-primary | `input` | count | 1 | 0 |
| page-today__tablet__hover-primary | `label` | count | 1 | 0 |
| page-today__tablet__hover-primary | `.panel`[0] | height | 407px | 126.5px |
| page-today__tablet__hover-primary | `.panel`[0] | box.y | 613px | 525px |
| page-today__tablet__hover-primary | `.badge` | count | 2 | 0 |
| page-today__tablet__hover-primary | `.row` | count | 4 | 0 |
| page-today__tablet__hover-primary | `footer`[0] | box.y | 1084px | 671px |
| page-today__tablet__hover-nav | `body`[0] | height | 1170px | 757px |
| page-today__tablet__hover-nav | `h2`[0] | box.y | 638px | 550px |
| page-today__tablet__hover-nav | `button` | count | 13 | 12 |
| page-today__tablet__hover-nav | `input` | count | 1 | 0 |
| page-today__tablet__hover-nav | `label` | count | 1 | 0 |
| page-today__tablet__hover-nav | `.panel`[0] | height | 407px | 126.5px |
| page-today__tablet__hover-nav | `.panel`[0] | box.y | 613px | 525px |
| page-today__tablet__hover-nav | `.badge` | count | 2 | 0 |
| page-today__tablet__hover-nav | `.row` | count | 4 | 0 |
| page-today__tablet__hover-nav | `footer`[0] | box.y | 1084px | 671px |
| page-today__tablet__focus-nav | `body`[0] | height | 1170px | 757px |
| page-today__tablet__focus-nav | `h2`[0] | box.y | 638px | 550px |
| page-today__tablet__focus-nav | `button` | count | 13 | 12 |
| page-today__tablet__focus-nav | `input` | count | 1 | 0 |
| page-today__tablet__focus-nav | `label` | count | 1 | 0 |
| page-today__tablet__focus-nav | `.panel`[0] | height | 407px | 126.5px |
| page-today__tablet__focus-nav | `.panel`[0] | box.y | 613px | 525px |
| page-today__tablet__focus-nav | `.badge` | count | 2 | 0 |
| page-today__tablet__focus-nav | `.row` | count | 4 | 0 |
| page-today__tablet__focus-nav | `footer`[0] | box.y | 1084px | 671px |
| page-gold-ledger__tablet__default | `body`[0] | height | 1259.5px | 757px |
| page-gold-ledger__tablet__default | `h2` | count | 2 | 1 |
| page-gold-ledger__tablet__default | `button` | count | 15 | 12 |
| page-gold-ledger__tablet__default | `.panel` | count | 2 | 1 |
| page-gold-ledger__tablet__default | `footer`[0] | box.y | 1174px | 671px |
| page-gold-ledger__tablet__hover-primary | `body`[0] | height | 1259.5px | 757px |
| page-gold-ledger__tablet__hover-primary | `h2` | count | 2 | 1 |
| page-gold-ledger__tablet__hover-primary | `button` | count | 15 | 12 |
| page-gold-ledger__tablet__hover-primary | `.panel` | count | 2 | 1 |
| page-gold-ledger__tablet__hover-primary | `footer`[0] | box.y | 1174px | 671px |
| page-gold-ledger__tablet__hover-nav | `body`[0] | height | 1259.5px | 757px |
| page-gold-ledger__tablet__hover-nav | `h2` | count | 2 | 1 |
| page-gold-ledger__tablet__hover-nav | `button` | count | 15 | 12 |
| page-gold-ledger__tablet__hover-nav | `.panel` | count | 2 | 1 |
| page-gold-ledger__tablet__hover-nav | `footer`[0] | box.y | 1174px | 671px |
| page-gold-ledger__tablet__focus-nav | `body`[0] | height | 1259.5px | 757px |
| page-gold-ledger__tablet__focus-nav | `h2` | count | 2 | 1 |
| page-gold-ledger__tablet__focus-nav | `button` | count | 15 | 12 |
| page-gold-ledger__tablet__focus-nav | `.panel` | count | 2 | 1 |
| page-gold-ledger__tablet__focus-nav | `footer`[0] | box.y | 1174px | 671px |
| page-silver-ledger__tablet__default | `body`[0] | height | 1366.5px | 757px |
| page-silver-ledger__tablet__default | `h2`[0] | box.y | 662px | 550px |
| page-silver-ledger__tablet__default | `h3` | count | 1 | 0 |
| page-silver-ledger__tablet__default | `button` | count | 17 | 12 |
| page-silver-ledger__tablet__default | `button.primary` | count | 3 | 1 |
| page-silver-ledger__tablet__default | `input` | count | 4 | 0 |
| page-silver-ledger__tablet__default | `select` | count | 1 | 0 |
| page-silver-ledger__tablet__default | `label` | count | 5 | 0 |
| page-silver-ledger__tablet__default | `.panel` | count | 3 | 1 |
| page-silver-ledger__tablet__default | `.badge` | count | 1 | 0 |
| page-silver-ledger__tablet__default | `.stat` | count | 2 | 0 |
| page-silver-ledger__tablet__default | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__tablet__default | `.row` | count | 1 | 0 |
| page-silver-ledger__tablet__default | `footer`[0] | box.y | 1281px | 671px |
| page-silver-ledger__tablet__hover-primary | `body`[0] | height | 1366.5px | 757px |
| page-silver-ledger__tablet__hover-primary | `h2`[0] | box.y | 662px | 550px |
| page-silver-ledger__tablet__hover-primary | `h3` | count | 1 | 0 |
| page-silver-ledger__tablet__hover-primary | `button` | count | 17 | 12 |
| page-silver-ledger__tablet__hover-primary | `button.primary` | count | 3 | 1 |
| page-silver-ledger__tablet__hover-primary | `input` | count | 4 | 0 |
| page-silver-ledger__tablet__hover-primary | `select` | count | 1 | 0 |
| page-silver-ledger__tablet__hover-primary | `label` | count | 5 | 0 |
| page-silver-ledger__tablet__hover-primary | `.panel` | count | 3 | 1 |
| page-silver-ledger__tablet__hover-primary | `.badge` | count | 1 | 0 |
| page-silver-ledger__tablet__hover-primary | `.stat` | count | 2 | 0 |
| page-silver-ledger__tablet__hover-primary | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__tablet__hover-primary | `.row` | count | 1 | 0 |
| page-silver-ledger__tablet__hover-primary | `footer`[0] | box.y | 1281px | 671px |
| page-silver-ledger__tablet__hover-nav | `body`[0] | height | 1366.5px | 757px |
| page-silver-ledger__tablet__hover-nav | `h2`[0] | box.y | 662px | 550px |
| page-silver-ledger__tablet__hover-nav | `h3` | count | 1 | 0 |
| page-silver-ledger__tablet__hover-nav | `button` | count | 17 | 12 |
| page-silver-ledger__tablet__hover-nav | `button.primary` | count | 3 | 1 |
| page-silver-ledger__tablet__hover-nav | `input` | count | 4 | 0 |
| page-silver-ledger__tablet__hover-nav | `select` | count | 1 | 0 |
| page-silver-ledger__tablet__hover-nav | `label` | count | 5 | 0 |
| page-silver-ledger__tablet__hover-nav | `.panel` | count | 3 | 1 |
| page-silver-ledger__tablet__hover-nav | `.badge` | count | 1 | 0 |
| page-silver-ledger__tablet__hover-nav | `.stat` | count | 2 | 0 |
| page-silver-ledger__tablet__hover-nav | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__tablet__hover-nav | `.row` | count | 1 | 0 |
| page-silver-ledger__tablet__hover-nav | `footer`[0] | box.y | 1281px | 671px |
| page-silver-ledger__tablet__focus-nav | `body`[0] | height | 1366.5px | 757px |
| page-silver-ledger__tablet__focus-nav | `h2`[0] | box.y | 662px | 550px |
| page-silver-ledger__tablet__focus-nav | `h3` | count | 1 | 0 |
| page-silver-ledger__tablet__focus-nav | `button` | count | 17 | 12 |
| page-silver-ledger__tablet__focus-nav | `button.primary` | count | 3 | 1 |
| page-silver-ledger__tablet__focus-nav | `input` | count | 4 | 0 |
| page-silver-ledger__tablet__focus-nav | `select` | count | 1 | 0 |
| page-silver-ledger__tablet__focus-nav | `label` | count | 5 | 0 |
| page-silver-ledger__tablet__focus-nav | `.panel` | count | 3 | 1 |
| page-silver-ledger__tablet__focus-nav | `.badge` | count | 1 | 0 |
| page-silver-ledger__tablet__focus-nav | `.stat` | count | 2 | 0 |
| page-silver-ledger__tablet__focus-nav | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__tablet__focus-nav | `.row` | count | 1 | 0 |
| page-silver-ledger__tablet__focus-nav | `footer`[0] | box.y | 1281px | 671px |
| page-reference-rate-pending__tablet__default | `body`[0] | height | 1004.5px | 757px |
| page-reference-rate-pending__tablet__default | `button` | count | 13 | 12 |
| page-reference-rate-pending__tablet__default | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__tablet__default | `input` | count | 2 | 0 |
| page-reference-rate-pending__tablet__default | `label` | count | 2 | 0 |
| page-reference-rate-pending__tablet__default | `.panel`[0] | height | 374px | 126.5px |
| page-reference-rate-pending__tablet__default | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__tablet__default | `footer`[0] | box.y | 919px | 671px |
| page-reference-rate-pending__tablet__hover-primary | `body`[0] | height | 1004.5px | 757px |
| page-reference-rate-pending__tablet__hover-primary | `button` | count | 13 | 12 |
| page-reference-rate-pending__tablet__hover-primary | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__tablet__hover-primary | `input` | count | 2 | 0 |
| page-reference-rate-pending__tablet__hover-primary | `label` | count | 2 | 0 |
| page-reference-rate-pending__tablet__hover-primary | `.panel`[0] | height | 374px | 126.5px |
| page-reference-rate-pending__tablet__hover-primary | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__tablet__hover-primary | `footer`[0] | box.y | 919px | 671px |
| page-reference-rate-pending__tablet__hover-nav | `body`[0] | height | 1004.5px | 757px |
| page-reference-rate-pending__tablet__hover-nav | `button` | count | 13 | 12 |
| page-reference-rate-pending__tablet__hover-nav | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__tablet__hover-nav | `input` | count | 2 | 0 |
| page-reference-rate-pending__tablet__hover-nav | `label` | count | 2 | 0 |
| page-reference-rate-pending__tablet__hover-nav | `.panel`[0] | height | 374px | 126.5px |
| page-reference-rate-pending__tablet__hover-nav | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__tablet__hover-nav | `footer`[0] | box.y | 919px | 671px |
| page-reference-rate-pending__tablet__focus-nav | `body`[0] | height | 1004.5px | 757px |
| page-reference-rate-pending__tablet__focus-nav | `button` | count | 13 | 12 |
| page-reference-rate-pending__tablet__focus-nav | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__tablet__focus-nav | `input` | count | 2 | 0 |
| page-reference-rate-pending__tablet__focus-nav | `label` | count | 2 | 0 |
| page-reference-rate-pending__tablet__focus-nav | `.panel`[0] | height | 374px | 126.5px |
| page-reference-rate-pending__tablet__focus-nav | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__tablet__focus-nav | `footer`[0] | box.y | 919px | 671px |
| page-deliveries__tablet__default | `body`[0] | height | 1320.5px | 757px |
| page-deliveries__tablet__default | `h2`[0] | width | 235.688px | 678px |
| page-deliveries__tablet__default | `h2`[0] | box.y | 654px | 550px |
| page-deliveries__tablet__default | `button` | count | 18 | 12 |
| page-deliveries__tablet__default | `button.primary` | count | 2 | 1 |
| page-deliveries__tablet__default | `input` | count | 1 | 0 |
| page-deliveries__tablet__default | `label` | count | 1 | 0 |
| page-deliveries__tablet__default | `.panel`[0] | height | 601.5px | 126.5px |
| page-deliveries__tablet__default | `.panel`[0] | box.y | 613px | 525px |
| page-deliveries__tablet__default | `.notice` | count | 2 | 1 |
| page-deliveries__tablet__default | `.badge` | count | 1 | 0 |
| page-deliveries__tablet__default | `.row` | count | 1 | 0 |
| page-deliveries__tablet__default | `footer`[0] | box.y | 1235px | 671px |
| page-deliveries__tablet__hover-primary | `body`[0] | height | 1320.5px | 757px |
| page-deliveries__tablet__hover-primary | `h2`[0] | width | 235.688px | 678px |
| page-deliveries__tablet__hover-primary | `h2`[0] | box.y | 654px | 550px |
| page-deliveries__tablet__hover-primary | `button` | count | 18 | 12 |
| page-deliveries__tablet__hover-primary | `button.primary` | count | 2 | 1 |
| page-deliveries__tablet__hover-primary | `input` | count | 1 | 0 |
| page-deliveries__tablet__hover-primary | `label` | count | 1 | 0 |
| page-deliveries__tablet__hover-primary | `.panel`[0] | height | 601.5px | 126.5px |
| page-deliveries__tablet__hover-primary | `.panel`[0] | box.y | 613px | 525px |
| page-deliveries__tablet__hover-primary | `.notice` | count | 2 | 1 |
| page-deliveries__tablet__hover-primary | `.badge` | count | 1 | 0 |
| page-deliveries__tablet__hover-primary | `.row` | count | 1 | 0 |
| page-deliveries__tablet__hover-primary | `footer`[0] | box.y | 1235px | 671px |
| page-deliveries__tablet__hover-nav | `body`[0] | height | 1320.5px | 757px |
| page-deliveries__tablet__hover-nav | `h2`[0] | width | 235.688px | 678px |
| page-deliveries__tablet__hover-nav | `h2`[0] | box.y | 654px | 550px |
| page-deliveries__tablet__hover-nav | `button` | count | 18 | 12 |
| page-deliveries__tablet__hover-nav | `button.primary` | count | 2 | 1 |
| page-deliveries__tablet__hover-nav | `input` | count | 1 | 0 |
| page-deliveries__tablet__hover-nav | `label` | count | 1 | 0 |
| page-deliveries__tablet__hover-nav | `.panel`[0] | height | 601.5px | 126.5px |
| page-deliveries__tablet__hover-nav | `.panel`[0] | box.y | 613px | 525px |
| page-deliveries__tablet__hover-nav | `.notice` | count | 2 | 1 |
| page-deliveries__tablet__hover-nav | `.badge` | count | 1 | 0 |
| page-deliveries__tablet__hover-nav | `.row` | count | 1 | 0 |
| page-deliveries__tablet__hover-nav | `footer`[0] | box.y | 1235px | 671px |
| page-deliveries__tablet__focus-nav | `body`[0] | height | 1320.5px | 757px |
| page-deliveries__tablet__focus-nav | `h2`[0] | width | 235.688px | 678px |
| page-deliveries__tablet__focus-nav | `h2`[0] | box.y | 654px | 550px |
| page-deliveries__tablet__focus-nav | `button` | count | 18 | 12 |
| page-deliveries__tablet__focus-nav | `button.primary` | count | 2 | 1 |
| page-deliveries__tablet__focus-nav | `input` | count | 1 | 0 |
| page-deliveries__tablet__focus-nav | `label` | count | 1 | 0 |
| page-deliveries__tablet__focus-nav | `.panel`[0] | height | 601.5px | 126.5px |
| page-deliveries__tablet__focus-nav | `.panel`[0] | box.y | 613px | 525px |
| page-deliveries__tablet__focus-nav | `.notice` | count | 2 | 1 |
| page-deliveries__tablet__focus-nav | `.badge` | count | 1 | 0 |
| page-deliveries__tablet__focus-nav | `.row` | count | 1 | 0 |
| page-deliveries__tablet__focus-nav | `footer`[0] | box.y | 1235px | 671px |
| page-received-and-due__tablet__default | `body`[0] | height | 1544px | 757px |
| page-received-and-due__tablet__default | `h2` | count | 2 | 1 |
| page-received-and-due__tablet__default | `button` | count | 13 | 12 |
| page-received-and-due__tablet__default | `button.primary` | count | 2 | 1 |
| page-received-and-due__tablet__default | `input` | count | 4 | 0 |
| page-received-and-due__tablet__default | `select` | count | 2 | 0 |
| page-received-and-due__tablet__default | `label` | count | 6 | 0 |
| page-received-and-due__tablet__default | `.panel` | count | 2 | 1 |
| page-received-and-due__tablet__default | `.notice` | count | 2 | 1 |
| page-received-and-due__tablet__default | `footer`[0] | box.y | 1458px | 671px |
| page-received-and-due__tablet__hover-primary | `body`[0] | height | 1544px | 757px |
| page-received-and-due__tablet__hover-primary | `h2` | count | 2 | 1 |
| page-received-and-due__tablet__hover-primary | `button` | count | 13 | 12 |
| page-received-and-due__tablet__hover-primary | `button.primary` | count | 2 | 1 |
| page-received-and-due__tablet__hover-primary | `input` | count | 4 | 0 |
| page-received-and-due__tablet__hover-primary | `select` | count | 2 | 0 |
| page-received-and-due__tablet__hover-primary | `label` | count | 6 | 0 |
| page-received-and-due__tablet__hover-primary | `.panel` | count | 2 | 1 |
| page-received-and-due__tablet__hover-primary | `.notice` | count | 2 | 1 |
| page-received-and-due__tablet__hover-primary | `footer`[0] | box.y | 1458px | 671px |
| page-received-and-due__tablet__hover-nav | `body`[0] | height | 1544px | 757px |
| page-received-and-due__tablet__hover-nav | `h2` | count | 2 | 1 |
| page-received-and-due__tablet__hover-nav | `button` | count | 13 | 12 |
| page-received-and-due__tablet__hover-nav | `button.primary` | count | 2 | 1 |
| page-received-and-due__tablet__hover-nav | `input` | count | 4 | 0 |
| page-received-and-due__tablet__hover-nav | `select` | count | 2 | 0 |
| page-received-and-due__tablet__hover-nav | `label` | count | 6 | 0 |
| page-received-and-due__tablet__hover-nav | `.panel` | count | 2 | 1 |
| page-received-and-due__tablet__hover-nav | `.notice` | count | 2 | 1 |
| page-received-and-due__tablet__hover-nav | `footer`[0] | box.y | 1458px | 671px |
| page-received-and-due__tablet__focus-nav | `body`[0] | height | 1544px | 757px |
| page-received-and-due__tablet__focus-nav | `h2` | count | 2 | 1 |
| page-received-and-due__tablet__focus-nav | `button` | count | 13 | 12 |
| page-received-and-due__tablet__focus-nav | `button.primary` | count | 2 | 1 |
| page-received-and-due__tablet__focus-nav | `input` | count | 4 | 0 |
| page-received-and-due__tablet__focus-nav | `select` | count | 2 | 0 |
| page-received-and-due__tablet__focus-nav | `label` | count | 6 | 0 |
| page-received-and-due__tablet__focus-nav | `.panel` | count | 2 | 1 |
| page-received-and-due__tablet__focus-nav | `.notice` | count | 2 | 1 |
| page-received-and-due__tablet__focus-nav | `footer`[0] | box.y | 1458px | 671px |
| page-stock__tablet__default | `body`[0] | height | 1527.5px | 757px |
| page-stock__tablet__default | `h2` | count | 2 | 1 |
| page-stock__tablet__default | `button` | count | 15 | 12 |
| page-stock__tablet__default | `input` | count | 1 | 0 |
| page-stock__tablet__default | `select` | count | 1 | 0 |
| page-stock__tablet__default | `label` | count | 3 | 0 |
| page-stock__tablet__default | `.panel` | count | 2 | 1 |
| page-stock__tablet__default | `.badge` | count | 1 | 0 |
| page-stock__tablet__default | `.row` | count | 2 | 0 |
| page-stock__tablet__default | `footer`[0] | box.y | 1442px | 671px |
| page-stock__tablet__hover-primary | `body`[0] | height | 1527.5px | 757px |
| page-stock__tablet__hover-primary | `h2` | count | 2 | 1 |
| page-stock__tablet__hover-primary | `button` | count | 15 | 12 |
| page-stock__tablet__hover-primary | `input` | count | 1 | 0 |
| page-stock__tablet__hover-primary | `select` | count | 1 | 0 |
| page-stock__tablet__hover-primary | `label` | count | 3 | 0 |
| page-stock__tablet__hover-primary | `.panel` | count | 2 | 1 |
| page-stock__tablet__hover-primary | `.badge` | count | 1 | 0 |
| page-stock__tablet__hover-primary | `.row` | count | 2 | 0 |
| page-stock__tablet__hover-primary | `footer`[0] | box.y | 1442px | 671px |
| page-stock__tablet__hover-nav | `body`[0] | height | 1527.5px | 757px |
| page-stock__tablet__hover-nav | `h2` | count | 2 | 1 |
| page-stock__tablet__hover-nav | `button` | count | 15 | 12 |
| page-stock__tablet__hover-nav | `input` | count | 1 | 0 |
| page-stock__tablet__hover-nav | `select` | count | 1 | 0 |
| page-stock__tablet__hover-nav | `label` | count | 3 | 0 |
| page-stock__tablet__hover-nav | `.panel` | count | 2 | 1 |
| page-stock__tablet__hover-nav | `.badge` | count | 1 | 0 |
| page-stock__tablet__hover-nav | `.row` | count | 2 | 0 |
| page-stock__tablet__hover-nav | `footer`[0] | box.y | 1442px | 671px |
| page-stock__tablet__focus-nav | `body`[0] | height | 1527.5px | 757px |
| page-stock__tablet__focus-nav | `h2` | count | 2 | 1 |
| page-stock__tablet__focus-nav | `button` | count | 15 | 12 |
| page-stock__tablet__focus-nav | `input` | count | 1 | 0 |
| page-stock__tablet__focus-nav | `select` | count | 1 | 0 |
| page-stock__tablet__focus-nav | `label` | count | 3 | 0 |
| page-stock__tablet__focus-nav | `.panel` | count | 2 | 1 |
| page-stock__tablet__focus-nav | `.badge` | count | 1 | 0 |
| page-stock__tablet__focus-nav | `.row` | count | 2 | 0 |
| page-stock__tablet__focus-nav | `footer`[0] | box.y | 1442px | 671px |
| page-contacts__tablet__default | `body`[0] | height | 1155.5px | 757px |
| page-contacts__tablet__default | `h2` | count | 2 | 1 |
| page-contacts__tablet__default | `button` | count | 14 | 12 |
| page-contacts__tablet__default | `.panel` | count | 2 | 1 |
| page-contacts__tablet__default | `.badge` | count | 1 | 0 |
| page-contacts__tablet__default | `.row` | count | 2 | 0 |
| page-contacts__tablet__default | `footer`[0] | box.y | 1070px | 671px |
| page-contacts__tablet__hover-primary | `body`[0] | height | 1155.5px | 757px |
| page-contacts__tablet__hover-primary | `h2` | count | 2 | 1 |
| page-contacts__tablet__hover-primary | `button` | count | 14 | 12 |
| page-contacts__tablet__hover-primary | `.panel` | count | 2 | 1 |
| page-contacts__tablet__hover-primary | `.badge` | count | 1 | 0 |
| page-contacts__tablet__hover-primary | `.row` | count | 2 | 0 |
| page-contacts__tablet__hover-primary | `footer`[0] | box.y | 1070px | 671px |
| page-contacts__tablet__hover-nav | `body`[0] | height | 1155.5px | 757px |
| page-contacts__tablet__hover-nav | `h2` | count | 2 | 1 |
| page-contacts__tablet__hover-nav | `button` | count | 14 | 12 |
| page-contacts__tablet__hover-nav | `.panel` | count | 2 | 1 |
| page-contacts__tablet__hover-nav | `.badge` | count | 1 | 0 |
| page-contacts__tablet__hover-nav | `.row` | count | 2 | 0 |
| page-contacts__tablet__hover-nav | `footer`[0] | box.y | 1070px | 671px |
| page-contacts__tablet__focus-nav | `body`[0] | height | 1155.5px | 757px |
| page-contacts__tablet__focus-nav | `h2` | count | 2 | 1 |
| page-contacts__tablet__focus-nav | `button` | count | 14 | 12 |
| page-contacts__tablet__focus-nav | `.panel` | count | 2 | 1 |
| page-contacts__tablet__focus-nav | `.badge` | count | 1 | 0 |
| page-contacts__tablet__focus-nav | `.row` | count | 2 | 0 |
| page-contacts__tablet__focus-nav | `footer`[0] | box.y | 1070px | 671px |
| page-activity-history__tablet__default | `body`[0] | height | 1107.5px | 757px |
| page-activity-history__tablet__default | `button` | count | 13 | 12 |
| page-activity-history__tablet__default | `.panel`[0] | height | 477px | 126.5px |
| page-activity-history__tablet__default | `footer`[0] | box.y | 1022px | 671px |
| page-activity-history__tablet__hover-primary | `body`[0] | height | 1107.5px | 757px |
| page-activity-history__tablet__hover-primary | `button` | count | 13 | 12 |
| page-activity-history__tablet__hover-primary | `.panel`[0] | height | 477px | 126.5px |
| page-activity-history__tablet__hover-primary | `footer`[0] | box.y | 1022px | 671px |
| page-activity-history__tablet__hover-nav | `body`[0] | height | 1107.5px | 757px |
| page-activity-history__tablet__hover-nav | `button` | count | 13 | 12 |
| page-activity-history__tablet__hover-nav | `.panel`[0] | height | 477px | 126.5px |
| page-activity-history__tablet__hover-nav | `footer`[0] | box.y | 1022px | 671px |
| page-activity-history__tablet__focus-nav | `body`[0] | height | 1107.5px | 757px |
| page-activity-history__tablet__focus-nav | `button` | count | 13 | 12 |
| page-activity-history__tablet__focus-nav | `.panel`[0] | height | 477px | 126.5px |
| page-activity-history__tablet__focus-nav | `footer`[0] | box.y | 1022px | 671px |
| page-settings__tablet__default | `body`[0] | height | 1602px | 757px |
| page-settings__tablet__default | `h2` | count | 3 | 1 |
| page-settings__tablet__default | `button` | count | 17 | 12 |
| page-settings__tablet__default | `input` | count | 4 | 0 |
| page-settings__tablet__default | `label` | count | 4 | 0 |
| page-settings__tablet__default | `.panel` | count | 3 | 1 |
| page-settings__tablet__default | `.notice` | count | 2 | 1 |
| page-settings__tablet__default | `footer`[0] | box.y | 1516px | 671px |
| page-settings__tablet__hover-primary | `body`[0] | height | 1602px | 757px |
| page-settings__tablet__hover-primary | `h2` | count | 3 | 1 |
| page-settings__tablet__hover-primary | `button` | count | 17 | 12 |
| page-settings__tablet__hover-primary | `input` | count | 4 | 0 |
| page-settings__tablet__hover-primary | `label` | count | 4 | 0 |
| page-settings__tablet__hover-primary | `.panel` | count | 3 | 1 |
| page-settings__tablet__hover-primary | `.notice` | count | 2 | 1 |
| page-settings__tablet__hover-primary | `footer`[0] | box.y | 1516px | 671px |
| page-settings__tablet__hover-nav | `body`[0] | height | 1602px | 757px |
| page-settings__tablet__hover-nav | `h2` | count | 3 | 1 |
| page-settings__tablet__hover-nav | `button` | count | 17 | 12 |
| page-settings__tablet__hover-nav | `input` | count | 4 | 0 |
| page-settings__tablet__hover-nav | `label` | count | 4 | 0 |
| page-settings__tablet__hover-nav | `.panel` | count | 3 | 1 |
| page-settings__tablet__hover-nav | `.notice` | count | 2 | 1 |
| page-settings__tablet__hover-nav | `footer`[0] | box.y | 1516px | 671px |
| page-settings__tablet__focus-nav | `body`[0] | height | 1602px | 757px |
| page-settings__tablet__focus-nav | `h2` | count | 3 | 1 |
| page-settings__tablet__focus-nav | `button` | count | 17 | 12 |
| page-settings__tablet__focus-nav | `input` | count | 4 | 0 |
| page-settings__tablet__focus-nav | `label` | count | 4 | 0 |
| page-settings__tablet__focus-nav | `.panel` | count | 3 | 1 |
| page-settings__tablet__focus-nav | `.notice` | count | 2 | 1 |
| page-settings__tablet__focus-nav | `footer`[0] | box.y | 1516px | 671px |
| dialogs__tablet__new-booking | `h2` | count | 3 | 2 |
| dialogs__tablet__new-booking | `button` | count | 18 | 16 |
| dialogs__tablet__new-booking | `button.primary` | count | 2 | 1 |
| dialogs__tablet__new-booking | `input` | count | 4 | 0 |
| dialogs__tablet__new-booking | `select` | count | 6 | 0 |
| dialogs__tablet__new-booking | `label` | count | 11 | 0 |
| dialogs__tablet__new-booking | `.notice` | count | 2 | 1 |
| dialogs__tablet__new-booking | `dialog`[0] | margin-top | 45px | auto |
| dialogs__tablet__new-booking | `dialog`[0] | margin-right | 44px | auto |
| dialogs__tablet__new-booking | `dialog`[0] | margin-bottom | 45px | auto |
| dialogs__tablet__new-booking | `dialog`[0] | margin-left | 44px | auto |
| dialogs__tablet__new-booking | `dialog`[0] | width | 680px | calc(100% - 32px) |
| dialogs__tablet__new-booking | `dialog`[0] | height | 810px | fit-content |
| dialogs__tablet__new-booking | `dialog`[0] | box.x | 44px | 0px |
| dialogs__tablet__new-booking | `dialog`[0] | box.y | 45px | 0px |
| page-today__phone-l__default | `body`[0] | height | 1033.69px | 620.688px |
| page-today__phone-l__default | `h2`[0] | box.y | 514px | 425px |
| page-today__phone-l__default | `button` | count | 13 | 12 |
| page-today__phone-l__default | `input` | count | 1 | 0 |
| page-today__phone-l__default | `label` | count | 1 | 0 |
| page-today__phone-l__default | `.panel`[0] | height | 391px | 110.5px |
| page-today__phone-l__default | `.panel`[0] | box.y | 497px | 408px |
| page-today__phone-l__default | `.badge` | count | 2 | 0 |
| page-today__phone-l__default | `.row` | count | 4 | 0 |
| page-today__phone-l__default | `footer`[0] | box.y | 952px | 539px |
| page-today__phone-l__hover-primary | `body`[0] | height | 1033.69px | 620.688px |
| page-today__phone-l__hover-primary | `h2`[0] | box.y | 514px | 425px |
| page-today__phone-l__hover-primary | `button` | count | 13 | 12 |
| page-today__phone-l__hover-primary | `input` | count | 1 | 0 |
| page-today__phone-l__hover-primary | `label` | count | 1 | 0 |
| page-today__phone-l__hover-primary | `.panel`[0] | height | 391px | 110.5px |
| page-today__phone-l__hover-primary | `.panel`[0] | box.y | 497px | 408px |
| page-today__phone-l__hover-primary | `.badge` | count | 2 | 0 |
| page-today__phone-l__hover-primary | `.row` | count | 4 | 0 |
| page-today__phone-l__hover-primary | `footer`[0] | box.y | 952px | 539px |
| page-today__phone-l__hover-nav | `body`[0] | height | 1033.69px | 620.688px |
| page-today__phone-l__hover-nav | `h2`[0] | box.y | 514px | 425px |
| page-today__phone-l__hover-nav | `button` | count | 13 | 12 |
| page-today__phone-l__hover-nav | `input` | count | 1 | 0 |
| page-today__phone-l__hover-nav | `label` | count | 1 | 0 |
| page-today__phone-l__hover-nav | `.panel`[0] | height | 391px | 110.5px |
| page-today__phone-l__hover-nav | `.panel`[0] | box.y | 497px | 408px |
| page-today__phone-l__hover-nav | `.badge` | count | 2 | 0 |
| page-today__phone-l__hover-nav | `.row` | count | 4 | 0 |
| page-today__phone-l__hover-nav | `footer`[0] | box.y | 952px | 539px |
| page-today__phone-l__focus-nav | `body`[0] | height | 1033.69px | 620.688px |
| page-today__phone-l__focus-nav | `h2`[0] | box.y | 514px | 425px |
| page-today__phone-l__focus-nav | `button` | count | 13 | 12 |
| page-today__phone-l__focus-nav | `input` | count | 1 | 0 |
| page-today__phone-l__focus-nav | `label` | count | 1 | 0 |
| page-today__phone-l__focus-nav | `.panel`[0] | height | 391px | 110.5px |
| page-today__phone-l__focus-nav | `.panel`[0] | box.y | 497px | 408px |
| page-today__phone-l__focus-nav | `.badge` | count | 2 | 0 |
| page-today__phone-l__focus-nav | `.row` | count | 4 | 0 |
| page-today__phone-l__focus-nav | `footer`[0] | box.y | 952px | 539px |
| page-gold-ledger__phone-l__default | `body`[0] | height | 1206.69px | 620.688px |
| page-gold-ledger__phone-l__default | `h2` | count | 2 | 1 |
| page-gold-ledger__phone-l__default | `button` | count | 15 | 12 |
| page-gold-ledger__phone-l__default | `.panel` | count | 2 | 1 |
| page-gold-ledger__phone-l__default | `footer`[0] | box.y | 1125px | 539px |
| page-gold-ledger__phone-l__hover-primary | `body`[0] | height | 1206.69px | 620.688px |
| page-gold-ledger__phone-l__hover-primary | `h2` | count | 2 | 1 |
| page-gold-ledger__phone-l__hover-primary | `button` | count | 15 | 12 |
| page-gold-ledger__phone-l__hover-primary | `.panel` | count | 2 | 1 |
| page-gold-ledger__phone-l__hover-primary | `footer`[0] | box.y | 1125px | 539px |
| page-gold-ledger__phone-l__hover-nav | `body`[0] | height | 1206.69px | 620.688px |
| page-gold-ledger__phone-l__hover-nav | `h2` | count | 2 | 1 |
| page-gold-ledger__phone-l__hover-nav | `button` | count | 15 | 12 |
| page-gold-ledger__phone-l__hover-nav | `.panel` | count | 2 | 1 |
| page-gold-ledger__phone-l__hover-nav | `footer`[0] | box.y | 1125px | 539px |
| page-gold-ledger__phone-l__focus-nav | `body`[0] | height | 1206.69px | 620.688px |
| page-gold-ledger__phone-l__focus-nav | `h2` | count | 2 | 1 |
| page-gold-ledger__phone-l__focus-nav | `button` | count | 15 | 12 |
| page-gold-ledger__phone-l__focus-nav | `.panel` | count | 2 | 1 |
| page-gold-ledger__phone-l__focus-nav | `footer`[0] | box.y | 1125px | 539px |
| page-silver-ledger__phone-l__default | `body`[0] | height | 1478.69px | 643.188px |
| page-silver-ledger__phone-l__default | `h2`[0] | box.y | 560px | 448px |
| page-silver-ledger__phone-l__default | `h3` | count | 1 | 0 |
| page-silver-ledger__phone-l__default | `button` | count | 17 | 12 |
| page-silver-ledger__phone-l__default | `button.primary` | count | 3 | 1 |
| page-silver-ledger__phone-l__default | `input` | count | 4 | 0 |
| page-silver-ledger__phone-l__default | `select` | count | 1 | 0 |
| page-silver-ledger__phone-l__default | `label` | count | 5 | 0 |
| page-silver-ledger__phone-l__default | `.panel` | count | 3 | 1 |
| page-silver-ledger__phone-l__default | `.badge` | count | 1 | 0 |
| page-silver-ledger__phone-l__default | `.stat` | count | 2 | 0 |
| page-silver-ledger__phone-l__default | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__phone-l__default | `.row` | count | 1 | 0 |
| page-silver-ledger__phone-l__default | `footer`[0] | box.y | 1397px | 561px |
| page-silver-ledger__phone-l__hover-primary | `body`[0] | height | 1478.69px | 643.188px |
| page-silver-ledger__phone-l__hover-primary | `h2`[0] | box.y | 560px | 448px |
| page-silver-ledger__phone-l__hover-primary | `h3` | count | 1 | 0 |
| page-silver-ledger__phone-l__hover-primary | `button` | count | 17 | 12 |
| page-silver-ledger__phone-l__hover-primary | `button.primary` | count | 3 | 1 |
| page-silver-ledger__phone-l__hover-primary | `input` | count | 4 | 0 |
| page-silver-ledger__phone-l__hover-primary | `select` | count | 1 | 0 |
| page-silver-ledger__phone-l__hover-primary | `label` | count | 5 | 0 |
| page-silver-ledger__phone-l__hover-primary | `.panel` | count | 3 | 1 |
| page-silver-ledger__phone-l__hover-primary | `.badge` | count | 1 | 0 |
| page-silver-ledger__phone-l__hover-primary | `.stat` | count | 2 | 0 |
| page-silver-ledger__phone-l__hover-primary | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__phone-l__hover-primary | `.row` | count | 1 | 0 |
| page-silver-ledger__phone-l__hover-primary | `footer`[0] | box.y | 1397px | 561px |
| page-silver-ledger__phone-l__hover-nav | `body`[0] | height | 1478.69px | 643.188px |
| page-silver-ledger__phone-l__hover-nav | `h2`[0] | box.y | 560px | 448px |
| page-silver-ledger__phone-l__hover-nav | `h3` | count | 1 | 0 |
| page-silver-ledger__phone-l__hover-nav | `button` | count | 17 | 12 |
| page-silver-ledger__phone-l__hover-nav | `button.primary` | count | 3 | 1 |
| page-silver-ledger__phone-l__hover-nav | `input` | count | 4 | 0 |
| page-silver-ledger__phone-l__hover-nav | `select` | count | 1 | 0 |
| page-silver-ledger__phone-l__hover-nav | `label` | count | 5 | 0 |
| page-silver-ledger__phone-l__hover-nav | `.panel` | count | 3 | 1 |
| page-silver-ledger__phone-l__hover-nav | `.badge` | count | 1 | 0 |
| page-silver-ledger__phone-l__hover-nav | `.stat` | count | 2 | 0 |
| page-silver-ledger__phone-l__hover-nav | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__phone-l__hover-nav | `.row` | count | 1 | 0 |
| page-silver-ledger__phone-l__hover-nav | `footer`[0] | box.y | 1397px | 561px |
| page-silver-ledger__phone-l__focus-nav | `body`[0] | height | 1478.69px | 643.188px |
| page-silver-ledger__phone-l__focus-nav | `h2`[0] | box.y | 560px | 448px |
| page-silver-ledger__phone-l__focus-nav | `h3` | count | 1 | 0 |
| page-silver-ledger__phone-l__focus-nav | `button` | count | 17 | 12 |
| page-silver-ledger__phone-l__focus-nav | `button.primary` | count | 3 | 1 |
| page-silver-ledger__phone-l__focus-nav | `input` | count | 4 | 0 |
| page-silver-ledger__phone-l__focus-nav | `select` | count | 1 | 0 |
| page-silver-ledger__phone-l__focus-nav | `label` | count | 5 | 0 |
| page-silver-ledger__phone-l__focus-nav | `.panel` | count | 3 | 1 |
| page-silver-ledger__phone-l__focus-nav | `.badge` | count | 1 | 0 |
| page-silver-ledger__phone-l__focus-nav | `.stat` | count | 2 | 0 |
| page-silver-ledger__phone-l__focus-nav | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__phone-l__focus-nav | `.row` | count | 1 | 0 |
| page-silver-ledger__phone-l__focus-nav | `footer`[0] | box.y | 1397px | 561px |
| page-reference-rate-pending__phone-l__default | `body`[0] | height | 960.688px | 620.688px |
| page-reference-rate-pending__phone-l__default | `button` | count | 13 | 12 |
| page-reference-rate-pending__phone-l__default | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__phone-l__default | `input` | count | 2 | 0 |
| page-reference-rate-pending__phone-l__default | `label` | count | 2 | 0 |
| page-reference-rate-pending__phone-l__default | `.panel`[0] | height | 450.5px | 110.5px |
| page-reference-rate-pending__phone-l__default | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__phone-l__default | `footer`[0] | box.y | 879px | 539px |
| page-reference-rate-pending__phone-l__hover-primary | `body`[0] | height | 960.688px | 620.688px |
| page-reference-rate-pending__phone-l__hover-primary | `button` | count | 13 | 12 |
| page-reference-rate-pending__phone-l__hover-primary | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__phone-l__hover-primary | `input` | count | 2 | 0 |
| page-reference-rate-pending__phone-l__hover-primary | `label` | count | 2 | 0 |
| page-reference-rate-pending__phone-l__hover-primary | `.panel`[0] | height | 450.5px | 110.5px |
| page-reference-rate-pending__phone-l__hover-primary | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__phone-l__hover-primary | `footer`[0] | box.y | 879px | 539px |
| page-reference-rate-pending__phone-l__hover-nav | `body`[0] | height | 960.688px | 620.688px |
| page-reference-rate-pending__phone-l__hover-nav | `button` | count | 13 | 12 |
| page-reference-rate-pending__phone-l__hover-nav | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__phone-l__hover-nav | `input` | count | 2 | 0 |
| page-reference-rate-pending__phone-l__hover-nav | `label` | count | 2 | 0 |
| page-reference-rate-pending__phone-l__hover-nav | `.panel`[0] | height | 450.5px | 110.5px |
| page-reference-rate-pending__phone-l__hover-nav | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__phone-l__hover-nav | `footer`[0] | box.y | 879px | 539px |
| page-reference-rate-pending__phone-l__focus-nav | `body`[0] | height | 960.688px | 620.688px |
| page-reference-rate-pending__phone-l__focus-nav | `button` | count | 13 | 12 |
| page-reference-rate-pending__phone-l__focus-nav | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__phone-l__focus-nav | `input` | count | 2 | 0 |
| page-reference-rate-pending__phone-l__focus-nav | `label` | count | 2 | 0 |
| page-reference-rate-pending__phone-l__focus-nav | `.panel`[0] | height | 450.5px | 110.5px |
| page-reference-rate-pending__phone-l__focus-nav | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__phone-l__focus-nav | `footer`[0] | box.y | 879px | 539px |
| page-deliveries__phone-l__default | `body`[0] | height | 1261.19px | 620.688px |
| page-deliveries__phone-l__default | `h2`[0] | width | 235.688px | 584px |
| page-deliveries__phone-l__default | `h2`[0] | box.y | 530px | 425px |
| page-deliveries__phone-l__default | `button` | count | 18 | 12 |
| page-deliveries__phone-l__default | `button.primary` | count | 2 | 1 |
| page-deliveries__phone-l__default | `input` | count | 1 | 0 |
| page-deliveries__phone-l__default | `label` | count | 1 | 0 |
| page-deliveries__phone-l__default | `.panel`[0] | height | 662.5px | 110.5px |
| page-deliveries__phone-l__default | `.panel`[0] | box.y | 497px | 408px |
| page-deliveries__phone-l__default | `.notice` | count | 2 | 1 |
| page-deliveries__phone-l__default | `.badge` | count | 1 | 0 |
| page-deliveries__phone-l__default | `.row` | count | 1 | 0 |
| page-deliveries__phone-l__default | `footer`[0] | box.y | 1179px | 539px |
| page-deliveries__phone-l__hover-primary | `body`[0] | height | 1261.19px | 620.688px |
| page-deliveries__phone-l__hover-primary | `h2`[0] | width | 235.688px | 584px |
| page-deliveries__phone-l__hover-primary | `h2`[0] | box.y | 530px | 425px |
| page-deliveries__phone-l__hover-primary | `button` | count | 18 | 12 |
| page-deliveries__phone-l__hover-primary | `button.primary` | count | 2 | 1 |
| page-deliveries__phone-l__hover-primary | `input` | count | 1 | 0 |
| page-deliveries__phone-l__hover-primary | `label` | count | 1 | 0 |
| page-deliveries__phone-l__hover-primary | `.panel`[0] | height | 662.5px | 110.5px |
| page-deliveries__phone-l__hover-primary | `.panel`[0] | box.y | 497px | 408px |
| page-deliveries__phone-l__hover-primary | `.notice` | count | 2 | 1 |
| page-deliveries__phone-l__hover-primary | `.badge` | count | 1 | 0 |
| page-deliveries__phone-l__hover-primary | `.row` | count | 1 | 0 |
| page-deliveries__phone-l__hover-primary | `footer`[0] | box.y | 1179px | 539px |
| page-deliveries__phone-l__hover-nav | `body`[0] | height | 1261.19px | 620.688px |
| page-deliveries__phone-l__hover-nav | `h2`[0] | width | 235.688px | 584px |
| page-deliveries__phone-l__hover-nav | `h2`[0] | box.y | 530px | 425px |
| page-deliveries__phone-l__hover-nav | `button` | count | 18 | 12 |
| page-deliveries__phone-l__hover-nav | `button.primary` | count | 2 | 1 |
| page-deliveries__phone-l__hover-nav | `input` | count | 1 | 0 |
| page-deliveries__phone-l__hover-nav | `label` | count | 1 | 0 |
| page-deliveries__phone-l__hover-nav | `.panel`[0] | height | 662.5px | 110.5px |
| page-deliveries__phone-l__hover-nav | `.panel`[0] | box.y | 497px | 408px |
| page-deliveries__phone-l__hover-nav | `.notice` | count | 2 | 1 |
| page-deliveries__phone-l__hover-nav | `.badge` | count | 1 | 0 |
| page-deliveries__phone-l__hover-nav | `.row` | count | 1 | 0 |
| page-deliveries__phone-l__hover-nav | `footer`[0] | box.y | 1179px | 539px |
| page-deliveries__phone-l__focus-nav | `body`[0] | height | 1261.19px | 620.688px |
| page-deliveries__phone-l__focus-nav | `h2`[0] | width | 235.688px | 584px |
| page-deliveries__phone-l__focus-nav | `h2`[0] | box.y | 530px | 425px |
| page-deliveries__phone-l__focus-nav | `button` | count | 18 | 12 |
| page-deliveries__phone-l__focus-nav | `button.primary` | count | 2 | 1 |
| page-deliveries__phone-l__focus-nav | `input` | count | 1 | 0 |
| page-deliveries__phone-l__focus-nav | `label` | count | 1 | 0 |
| page-deliveries__phone-l__focus-nav | `.panel`[0] | height | 662.5px | 110.5px |
| page-deliveries__phone-l__focus-nav | `.panel`[0] | box.y | 497px | 408px |
| page-deliveries__phone-l__focus-nav | `.notice` | count | 2 | 1 |
| page-deliveries__phone-l__focus-nav | `.badge` | count | 1 | 0 |
| page-deliveries__phone-l__focus-nav | `.row` | count | 1 | 0 |
| page-deliveries__phone-l__focus-nav | `footer`[0] | box.y | 1179px | 539px |
| page-received-and-due__phone-l__default | `body`[0] | height | 1599.19px | 643.188px |
| page-received-and-due__phone-l__default | `h2` | count | 2 | 1 |
| page-received-and-due__phone-l__default | `button` | count | 13 | 12 |
| page-received-and-due__phone-l__default | `button.primary` | count | 2 | 1 |
| page-received-and-due__phone-l__default | `input` | count | 4 | 0 |
| page-received-and-due__phone-l__default | `select` | count | 2 | 0 |
| page-received-and-due__phone-l__default | `label` | count | 6 | 0 |
| page-received-and-due__phone-l__default | `.panel` | count | 2 | 1 |
| page-received-and-due__phone-l__default | `.notice` | count | 2 | 1 |
| page-received-and-due__phone-l__default | `footer`[0] | box.y | 1517px | 561px |
| page-received-and-due__phone-l__hover-primary | `body`[0] | height | 1599.19px | 643.188px |
| page-received-and-due__phone-l__hover-primary | `h2` | count | 2 | 1 |
| page-received-and-due__phone-l__hover-primary | `button` | count | 13 | 12 |
| page-received-and-due__phone-l__hover-primary | `button.primary` | count | 2 | 1 |
| page-received-and-due__phone-l__hover-primary | `input` | count | 4 | 0 |
| page-received-and-due__phone-l__hover-primary | `select` | count | 2 | 0 |
| page-received-and-due__phone-l__hover-primary | `label` | count | 6 | 0 |
| page-received-and-due__phone-l__hover-primary | `.panel` | count | 2 | 1 |
| page-received-and-due__phone-l__hover-primary | `.notice` | count | 2 | 1 |
| page-received-and-due__phone-l__hover-primary | `footer`[0] | box.y | 1517px | 561px |
| page-received-and-due__phone-l__hover-nav | `body`[0] | height | 1599.19px | 643.188px |
| page-received-and-due__phone-l__hover-nav | `h2` | count | 2 | 1 |
| page-received-and-due__phone-l__hover-nav | `button` | count | 13 | 12 |
| page-received-and-due__phone-l__hover-nav | `button.primary` | count | 2 | 1 |
| page-received-and-due__phone-l__hover-nav | `input` | count | 4 | 0 |
| page-received-and-due__phone-l__hover-nav | `select` | count | 2 | 0 |
| page-received-and-due__phone-l__hover-nav | `label` | count | 6 | 0 |
| page-received-and-due__phone-l__hover-nav | `.panel` | count | 2 | 1 |
| page-received-and-due__phone-l__hover-nav | `.notice` | count | 2 | 1 |
| page-received-and-due__phone-l__hover-nav | `footer`[0] | box.y | 1517px | 561px |
| page-received-and-due__phone-l__focus-nav | `body`[0] | height | 1599.19px | 643.188px |
| page-received-and-due__phone-l__focus-nav | `h2` | count | 2 | 1 |
| page-received-and-due__phone-l__focus-nav | `button` | count | 13 | 12 |
| page-received-and-due__phone-l__focus-nav | `button.primary` | count | 2 | 1 |
| page-received-and-due__phone-l__focus-nav | `input` | count | 4 | 0 |
| page-received-and-due__phone-l__focus-nav | `select` | count | 2 | 0 |
| page-received-and-due__phone-l__focus-nav | `label` | count | 6 | 0 |
| page-received-and-due__phone-l__focus-nav | `.panel` | count | 2 | 1 |
| page-received-and-due__phone-l__focus-nav | `.notice` | count | 2 | 1 |
| page-received-and-due__phone-l__focus-nav | `footer`[0] | box.y | 1517px | 561px |
| page-stock__phone-l__default | `body`[0] | height | 1375.19px | 620.688px |
| page-stock__phone-l__default | `h2` | count | 2 | 1 |
| page-stock__phone-l__default | `button` | count | 15 | 12 |
| page-stock__phone-l__default | `input` | count | 1 | 0 |
| page-stock__phone-l__default | `select` | count | 1 | 0 |
| page-stock__phone-l__default | `label` | count | 3 | 0 |
| page-stock__phone-l__default | `.panel` | count | 2 | 1 |
| page-stock__phone-l__default | `.badge` | count | 1 | 0 |
| page-stock__phone-l__default | `.row` | count | 2 | 0 |
| page-stock__phone-l__default | `footer`[0] | box.y | 1293px | 539px |
| page-stock__phone-l__hover-primary | `body`[0] | height | 1375.19px | 620.688px |
| page-stock__phone-l__hover-primary | `h2` | count | 2 | 1 |
| page-stock__phone-l__hover-primary | `button` | count | 15 | 12 |
| page-stock__phone-l__hover-primary | `input` | count | 1 | 0 |
| page-stock__phone-l__hover-primary | `select` | count | 1 | 0 |
| page-stock__phone-l__hover-primary | `label` | count | 3 | 0 |
| page-stock__phone-l__hover-primary | `.panel` | count | 2 | 1 |
| page-stock__phone-l__hover-primary | `.badge` | count | 1 | 0 |
| page-stock__phone-l__hover-primary | `.row` | count | 2 | 0 |
| page-stock__phone-l__hover-primary | `footer`[0] | box.y | 1293px | 539px |
| page-stock__phone-l__hover-nav | `body`[0] | height | 1375.19px | 620.688px |
| page-stock__phone-l__hover-nav | `h2` | count | 2 | 1 |
| page-stock__phone-l__hover-nav | `button` | count | 15 | 12 |
| page-stock__phone-l__hover-nav | `input` | count | 1 | 0 |
| page-stock__phone-l__hover-nav | `select` | count | 1 | 0 |
| page-stock__phone-l__hover-nav | `label` | count | 3 | 0 |
| page-stock__phone-l__hover-nav | `.panel` | count | 2 | 1 |
| page-stock__phone-l__hover-nav | `.badge` | count | 1 | 0 |
| page-stock__phone-l__hover-nav | `.row` | count | 2 | 0 |
| page-stock__phone-l__hover-nav | `footer`[0] | box.y | 1293px | 539px |
| page-stock__phone-l__focus-nav | `body`[0] | height | 1375.19px | 620.688px |
| page-stock__phone-l__focus-nav | `h2` | count | 2 | 1 |
| page-stock__phone-l__focus-nav | `button` | count | 15 | 12 |
| page-stock__phone-l__focus-nav | `input` | count | 1 | 0 |
| page-stock__phone-l__focus-nav | `select` | count | 1 | 0 |
| page-stock__phone-l__focus-nav | `label` | count | 3 | 0 |
| page-stock__phone-l__focus-nav | `.panel` | count | 2 | 1 |
| page-stock__phone-l__focus-nav | `.badge` | count | 1 | 0 |
| page-stock__phone-l__focus-nav | `.row` | count | 2 | 0 |
| page-stock__phone-l__focus-nav | `footer`[0] | box.y | 1293px | 539px |
| page-contacts__phone-l__default | `body`[0] | height | 1003.19px | 620.688px |
| page-contacts__phone-l__default | `h2` | count | 2 | 1 |
| page-contacts__phone-l__default | `button` | count | 14 | 12 |
| page-contacts__phone-l__default | `.panel` | count | 2 | 1 |
| page-contacts__phone-l__default | `.badge` | count | 1 | 0 |
| page-contacts__phone-l__default | `.row` | count | 2 | 0 |
| page-contacts__phone-l__default | `footer`[0] | box.y | 921px | 539px |
| page-contacts__phone-l__hover-primary | `body`[0] | height | 1003.19px | 620.688px |
| page-contacts__phone-l__hover-primary | `h2` | count | 2 | 1 |
| page-contacts__phone-l__hover-primary | `button` | count | 14 | 12 |
| page-contacts__phone-l__hover-primary | `.panel` | count | 2 | 1 |
| page-contacts__phone-l__hover-primary | `.badge` | count | 1 | 0 |
| page-contacts__phone-l__hover-primary | `.row` | count | 2 | 0 |
| page-contacts__phone-l__hover-primary | `footer`[0] | box.y | 921px | 539px |
| page-contacts__phone-l__hover-nav | `body`[0] | height | 1003.19px | 620.688px |
| page-contacts__phone-l__hover-nav | `h2` | count | 2 | 1 |
| page-contacts__phone-l__hover-nav | `button` | count | 14 | 12 |
| page-contacts__phone-l__hover-nav | `.panel` | count | 2 | 1 |
| page-contacts__phone-l__hover-nav | `.badge` | count | 1 | 0 |
| page-contacts__phone-l__hover-nav | `.row` | count | 2 | 0 |
| page-contacts__phone-l__hover-nav | `footer`[0] | box.y | 921px | 539px |
| page-contacts__phone-l__focus-nav | `body`[0] | height | 1003.19px | 620.688px |
| page-contacts__phone-l__focus-nav | `h2` | count | 2 | 1 |
| page-contacts__phone-l__focus-nav | `button` | count | 14 | 12 |
| page-contacts__phone-l__focus-nav | `.panel` | count | 2 | 1 |
| page-contacts__phone-l__focus-nav | `.badge` | count | 1 | 0 |
| page-contacts__phone-l__focus-nav | `.row` | count | 2 | 0 |
| page-contacts__phone-l__focus-nav | `footer`[0] | box.y | 921px | 539px |
| page-activity-history__phone-l__default | `body`[0] | height | 971.188px | 620.688px |
| page-activity-history__phone-l__default | `button` | count | 13 | 12 |
| page-activity-history__phone-l__default | `.panel`[0] | height | 461px | 110.5px |
| page-activity-history__phone-l__default | `footer`[0] | box.y | 889px | 539px |
| page-activity-history__phone-l__hover-primary | `body`[0] | height | 971.188px | 620.688px |
| page-activity-history__phone-l__hover-primary | `button` | count | 13 | 12 |
| page-activity-history__phone-l__hover-primary | `.panel`[0] | height | 461px | 110.5px |
| page-activity-history__phone-l__hover-primary | `footer`[0] | box.y | 889px | 539px |
| page-activity-history__phone-l__hover-nav | `body`[0] | height | 971.188px | 620.688px |
| page-activity-history__phone-l__hover-nav | `button` | count | 13 | 12 |
| page-activity-history__phone-l__hover-nav | `.panel`[0] | height | 461px | 110.5px |
| page-activity-history__phone-l__hover-nav | `footer`[0] | box.y | 889px | 539px |
| page-activity-history__phone-l__focus-nav | `body`[0] | height | 971.188px | 620.688px |
| page-activity-history__phone-l__focus-nav | `button` | count | 13 | 12 |
| page-activity-history__phone-l__focus-nav | `.panel`[0] | height | 461px | 110.5px |
| page-activity-history__phone-l__focus-nav | `footer`[0] | box.y | 889px | 539px |
| page-settings__phone-l__default | `body`[0] | height | 1638.19px | 620.688px |
| page-settings__phone-l__default | `h2` | count | 3 | 1 |
| page-settings__phone-l__default | `button` | count | 17 | 12 |
| page-settings__phone-l__default | `input` | count | 4 | 0 |
| page-settings__phone-l__default | `label` | count | 4 | 0 |
| page-settings__phone-l__default | `.panel` | count | 3 | 1 |
| page-settings__phone-l__default | `.notice` | count | 2 | 1 |
| page-settings__phone-l__default | `footer`[0] | box.y | 1556px | 539px |
| page-settings__phone-l__hover-primary | `body`[0] | height | 1638.19px | 620.688px |
| page-settings__phone-l__hover-primary | `h2` | count | 3 | 1 |
| page-settings__phone-l__hover-primary | `button` | count | 17 | 12 |
| page-settings__phone-l__hover-primary | `input` | count | 4 | 0 |
| page-settings__phone-l__hover-primary | `label` | count | 4 | 0 |
| page-settings__phone-l__hover-primary | `.panel` | count | 3 | 1 |
| page-settings__phone-l__hover-primary | `.notice` | count | 2 | 1 |
| page-settings__phone-l__hover-primary | `footer`[0] | box.y | 1556px | 539px |
| page-settings__phone-l__hover-nav | `body`[0] | height | 1638.19px | 620.688px |
| page-settings__phone-l__hover-nav | `h2` | count | 3 | 1 |
| page-settings__phone-l__hover-nav | `button` | count | 17 | 12 |
| page-settings__phone-l__hover-nav | `input` | count | 4 | 0 |
| page-settings__phone-l__hover-nav | `label` | count | 4 | 0 |
| page-settings__phone-l__hover-nav | `.panel` | count | 3 | 1 |
| page-settings__phone-l__hover-nav | `.notice` | count | 2 | 1 |
| page-settings__phone-l__hover-nav | `footer`[0] | box.y | 1556px | 539px |
| page-settings__phone-l__focus-nav | `body`[0] | height | 1638.19px | 620.688px |
| page-settings__phone-l__focus-nav | `h2` | count | 3 | 1 |
| page-settings__phone-l__focus-nav | `button` | count | 17 | 12 |
| page-settings__phone-l__focus-nav | `input` | count | 4 | 0 |
| page-settings__phone-l__focus-nav | `label` | count | 4 | 0 |
| page-settings__phone-l__focus-nav | `.panel` | count | 3 | 1 |
| page-settings__phone-l__focus-nav | `.notice` | count | 2 | 1 |
| page-settings__phone-l__focus-nav | `footer`[0] | box.y | 1556px | 539px |
| dialogs__phone-l__new-booking | `h2` | count | 3 | 2 |
| dialogs__phone-l__new-booking | `button` | count | 18 | 16 |
| dialogs__phone-l__new-booking | `button.primary` | count | 2 | 1 |
| dialogs__phone-l__new-booking | `input` | count | 4 | 0 |
| dialogs__phone-l__new-booking | `select` | count | 6 | 0 |
| dialogs__phone-l__new-booking | `label` | count | 11 | 0 |
| dialogs__phone-l__new-booking | `.notice` | count | 2 | 1 |
| dialogs__phone-l__new-booking | `dialog`[0] | margin-top | 45px | auto |
| dialogs__phone-l__new-booking | `dialog`[0] | margin-right | 16px | auto |
| dialogs__phone-l__new-booking | `dialog`[0] | margin-bottom | 45px | auto |
| dialogs__phone-l__new-booking | `dialog`[0] | margin-left | 16px | auto |
| dialogs__phone-l__new-booking | `dialog`[0] | width | 618px | calc(100% - 32px) |
| dialogs__phone-l__new-booking | `dialog`[0] | height | 810px | fit-content |
| dialogs__phone-l__new-booking | `dialog`[0] | box.x | 16px | 0px |
| dialogs__phone-l__new-booking | `dialog`[0] | box.y | 45px | 0px |
| page-today__mobile__default | `body`[0] | height | 1239.19px | 677.688px |
| page-today__mobile__default | `h2`[0] | height | 60px | 30px |
| page-today__mobile__default | `h2`[0] | box.y | 553px | 464px |
| page-today__mobile__default | `button` | count | 13 | 12 |
| page-today__mobile__default | `input` | count | 1 | 0 |
| page-today__mobile__default | `label` | count | 1 | 0 |
| page-today__mobile__default | `.panel`[0] | height | 539.5px | 110.5px |
| page-today__mobile__default | `.panel`[0] | box.y | 536px | 447px |
| page-today__mobile__default | `.badge` | count | 2 | 0 |
| page-today__mobile__default | `.row` | count | 4 | 0 |
| page-today__mobile__default | `footer`[0] | box.y | 1139px | 578px |
| page-today__mobile__hover-primary | `body`[0] | height | 1239.19px | 677.688px |
| page-today__mobile__hover-primary | `h2`[0] | height | 60px | 30px |
| page-today__mobile__hover-primary | `h2`[0] | box.y | 553px | 464px |
| page-today__mobile__hover-primary | `button` | count | 13 | 12 |
| page-today__mobile__hover-primary | `input` | count | 1 | 0 |
| page-today__mobile__hover-primary | `label` | count | 1 | 0 |
| page-today__mobile__hover-primary | `.panel`[0] | height | 539.5px | 110.5px |
| page-today__mobile__hover-primary | `.panel`[0] | box.y | 536px | 447px |
| page-today__mobile__hover-primary | `.badge` | count | 2 | 0 |
| page-today__mobile__hover-primary | `.row` | count | 4 | 0 |
| page-today__mobile__hover-primary | `footer`[0] | box.y | 1139px | 578px |
| page-today__mobile__hover-nav | `body`[0] | height | 1239.19px | 677.688px |
| page-today__mobile__hover-nav | `h2`[0] | height | 60px | 30px |
| page-today__mobile__hover-nav | `h2`[0] | box.y | 553px | 464px |
| page-today__mobile__hover-nav | `button` | count | 13 | 12 |
| page-today__mobile__hover-nav | `input` | count | 1 | 0 |
| page-today__mobile__hover-nav | `label` | count | 1 | 0 |
| page-today__mobile__hover-nav | `.panel`[0] | height | 539.5px | 110.5px |
| page-today__mobile__hover-nav | `.panel`[0] | box.y | 536px | 447px |
| page-today__mobile__hover-nav | `.badge` | count | 2 | 0 |
| page-today__mobile__hover-nav | `.row` | count | 4 | 0 |
| page-today__mobile__hover-nav | `footer`[0] | box.y | 1139px | 578px |
| page-today__mobile__focus-nav | `body`[0] | height | 1239.19px | 677.688px |
| page-today__mobile__focus-nav | `h2`[0] | height | 60px | 30px |
| page-today__mobile__focus-nav | `h2`[0] | box.y | 553px | 464px |
| page-today__mobile__focus-nav | `button` | count | 13 | 12 |
| page-today__mobile__focus-nav | `input` | count | 1 | 0 |
| page-today__mobile__focus-nav | `label` | count | 1 | 0 |
| page-today__mobile__focus-nav | `.panel`[0] | height | 539.5px | 110.5px |
| page-today__mobile__focus-nav | `.panel`[0] | box.y | 536px | 447px |
| page-today__mobile__focus-nav | `.badge` | count | 2 | 0 |
| page-today__mobile__focus-nav | `.row` | count | 4 | 0 |
| page-today__mobile__focus-nav | `footer`[0] | box.y | 1139px | 578px |
| page-gold-ledger__mobile__default | `body`[0] | height | 1435.69px | 700.188px |
| page-gold-ledger__mobile__default | `h2` | count | 2 | 1 |
| page-gold-ledger__mobile__default | `button` | count | 15 | 12 |
| page-gold-ledger__mobile__default | `.panel` | count | 2 | 1 |
| page-gold-ledger__mobile__default | `footer`[0] | box.y | 1336px | 600px |
| page-gold-ledger__mobile__hover-primary | `body`[0] | height | 1435.69px | 700.188px |
| page-gold-ledger__mobile__hover-primary | `h2` | count | 2 | 1 |
| page-gold-ledger__mobile__hover-primary | `button` | count | 15 | 12 |
| page-gold-ledger__mobile__hover-primary | `.panel` | count | 2 | 1 |
| page-gold-ledger__mobile__hover-primary | `footer`[0] | box.y | 1336px | 600px |
| page-gold-ledger__mobile__hover-nav | `body`[0] | height | 1435.69px | 700.188px |
| page-gold-ledger__mobile__hover-nav | `h2` | count | 2 | 1 |
| page-gold-ledger__mobile__hover-nav | `button` | count | 15 | 12 |
| page-gold-ledger__mobile__hover-nav | `.panel` | count | 2 | 1 |
| page-gold-ledger__mobile__hover-nav | `footer`[0] | box.y | 1336px | 600px |
| page-gold-ledger__mobile__focus-nav | `body`[0] | height | 1435.69px | 700.188px |
| page-gold-ledger__mobile__focus-nav | `h2` | count | 2 | 1 |
| page-gold-ledger__mobile__focus-nav | `button` | count | 15 | 12 |
| page-gold-ledger__mobile__focus-nav | `.panel` | count | 2 | 1 |
| page-gold-ledger__mobile__focus-nav | `footer`[0] | box.y | 1336px | 600px |
| page-silver-ledger__mobile__default | `body`[0] | height | 1773.19px | 722.688px |
| page-silver-ledger__mobile__default | `h2`[0] | box.y | 722px | 509px |
| page-silver-ledger__mobile__default | `h3` | count | 1 | 0 |
| page-silver-ledger__mobile__default | `button` | count | 17 | 12 |
| page-silver-ledger__mobile__default | `button.primary` | count | 3 | 1 |
| page-silver-ledger__mobile__default | `input` | count | 4 | 0 |
| page-silver-ledger__mobile__default | `select` | count | 1 | 0 |
| page-silver-ledger__mobile__default | `label` | count | 5 | 0 |
| page-silver-ledger__mobile__default | `.panel` | count | 3 | 1 |
| page-silver-ledger__mobile__default | `.badge` | count | 1 | 0 |
| page-silver-ledger__mobile__default | `.stat` | count | 2 | 0 |
| page-silver-ledger__mobile__default | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__mobile__default | `.row` | count | 1 | 0 |
| page-silver-ledger__mobile__default | `footer`[0] | box.y | 1673px | 623px |
| page-silver-ledger__mobile__hover-primary | `body`[0] | height | 1773.19px | 722.688px |
| page-silver-ledger__mobile__hover-primary | `h2`[0] | box.y | 722px | 509px |
| page-silver-ledger__mobile__hover-primary | `h3` | count | 1 | 0 |
| page-silver-ledger__mobile__hover-primary | `button` | count | 17 | 12 |
| page-silver-ledger__mobile__hover-primary | `button.primary` | count | 3 | 1 |
| page-silver-ledger__mobile__hover-primary | `input` | count | 4 | 0 |
| page-silver-ledger__mobile__hover-primary | `select` | count | 1 | 0 |
| page-silver-ledger__mobile__hover-primary | `label` | count | 5 | 0 |
| page-silver-ledger__mobile__hover-primary | `.panel` | count | 3 | 1 |
| page-silver-ledger__mobile__hover-primary | `.badge` | count | 1 | 0 |
| page-silver-ledger__mobile__hover-primary | `.stat` | count | 2 | 0 |
| page-silver-ledger__mobile__hover-primary | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__mobile__hover-primary | `.row` | count | 1 | 0 |
| page-silver-ledger__mobile__hover-primary | `footer`[0] | box.y | 1673px | 623px |
| page-silver-ledger__mobile__hover-nav | `body`[0] | height | 1773.19px | 722.688px |
| page-silver-ledger__mobile__hover-nav | `h2`[0] | box.y | 722px | 509px |
| page-silver-ledger__mobile__hover-nav | `h3` | count | 1 | 0 |
| page-silver-ledger__mobile__hover-nav | `button` | count | 17 | 12 |
| page-silver-ledger__mobile__hover-nav | `button.primary` | count | 3 | 1 |
| page-silver-ledger__mobile__hover-nav | `input` | count | 4 | 0 |
| page-silver-ledger__mobile__hover-nav | `select` | count | 1 | 0 |
| page-silver-ledger__mobile__hover-nav | `label` | count | 5 | 0 |
| page-silver-ledger__mobile__hover-nav | `.panel` | count | 3 | 1 |
| page-silver-ledger__mobile__hover-nav | `.badge` | count | 1 | 0 |
| page-silver-ledger__mobile__hover-nav | `.stat` | count | 2 | 0 |
| page-silver-ledger__mobile__hover-nav | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__mobile__hover-nav | `.row` | count | 1 | 0 |
| page-silver-ledger__mobile__hover-nav | `footer`[0] | box.y | 1673px | 623px |
| page-silver-ledger__mobile__focus-nav | `body`[0] | height | 1773.19px | 722.688px |
| page-silver-ledger__mobile__focus-nav | `h2`[0] | box.y | 722px | 509px |
| page-silver-ledger__mobile__focus-nav | `h3` | count | 1 | 0 |
| page-silver-ledger__mobile__focus-nav | `button` | count | 17 | 12 |
| page-silver-ledger__mobile__focus-nav | `button.primary` | count | 3 | 1 |
| page-silver-ledger__mobile__focus-nav | `input` | count | 4 | 0 |
| page-silver-ledger__mobile__focus-nav | `select` | count | 1 | 0 |
| page-silver-ledger__mobile__focus-nav | `label` | count | 5 | 0 |
| page-silver-ledger__mobile__focus-nav | `.panel` | count | 3 | 1 |
| page-silver-ledger__mobile__focus-nav | `.badge` | count | 1 | 0 |
| page-silver-ledger__mobile__focus-nav | `.stat` | count | 2 | 0 |
| page-silver-ledger__mobile__focus-nav | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__mobile__focus-nav | `.row` | count | 1 | 0 |
| page-silver-ledger__mobile__focus-nav | `footer`[0] | box.y | 1673px | 623px |
| page-reference-rate-pending__mobile__default | `body`[0] | height | 1146.38px | 731.375px |
| page-reference-rate-pending__mobile__default | `h2`[0] | height | 60px | 30px |
| page-reference-rate-pending__mobile__default | `button` | count | 13 | 12 |
| page-reference-rate-pending__mobile__default | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__mobile__default | `input` | count | 2 | 0 |
| page-reference-rate-pending__mobile__default | `label` | count | 2 | 0 |
| page-reference-rate-pending__mobile__default | `.panel`[0] | height | 525.5px | 110.5px |
| page-reference-rate-pending__mobile__default | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__mobile__default | `footer`[0] | box.y | 1046px | 631px |
| page-reference-rate-pending__mobile__hover-primary | `body`[0] | height | 1146.38px | 731.375px |
| page-reference-rate-pending__mobile__hover-primary | `h2`[0] | height | 60px | 30px |
| page-reference-rate-pending__mobile__hover-primary | `button` | count | 13 | 12 |
| page-reference-rate-pending__mobile__hover-primary | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__mobile__hover-primary | `input` | count | 2 | 0 |
| page-reference-rate-pending__mobile__hover-primary | `label` | count | 2 | 0 |
| page-reference-rate-pending__mobile__hover-primary | `.panel`[0] | height | 525.5px | 110.5px |
| page-reference-rate-pending__mobile__hover-primary | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__mobile__hover-primary | `footer`[0] | box.y | 1046px | 631px |
| page-reference-rate-pending__mobile__hover-nav | `body`[0] | height | 1146.38px | 731.375px |
| page-reference-rate-pending__mobile__hover-nav | `h2`[0] | height | 60px | 30px |
| page-reference-rate-pending__mobile__hover-nav | `button` | count | 13 | 12 |
| page-reference-rate-pending__mobile__hover-nav | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__mobile__hover-nav | `input` | count | 2 | 0 |
| page-reference-rate-pending__mobile__hover-nav | `label` | count | 2 | 0 |
| page-reference-rate-pending__mobile__hover-nav | `.panel`[0] | height | 525.5px | 110.5px |
| page-reference-rate-pending__mobile__hover-nav | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__mobile__hover-nav | `footer`[0] | box.y | 1046px | 631px |
| page-reference-rate-pending__mobile__focus-nav | `body`[0] | height | 1146.38px | 731.375px |
| page-reference-rate-pending__mobile__focus-nav | `h2`[0] | height | 60px | 30px |
| page-reference-rate-pending__mobile__focus-nav | `button` | count | 13 | 12 |
| page-reference-rate-pending__mobile__focus-nav | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__mobile__focus-nav | `input` | count | 2 | 0 |
| page-reference-rate-pending__mobile__focus-nav | `label` | count | 2 | 0 |
| page-reference-rate-pending__mobile__focus-nav | `.panel`[0] | height | 525.5px | 110.5px |
| page-reference-rate-pending__mobile__focus-nav | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__mobile__focus-nav | `footer`[0] | box.y | 1046px | 631px |
| page-deliveries__mobile__default | `body`[0] | height | 1588.19px | 700.188px |
| page-deliveries__mobile__default | `h2`[0] | width | 235.688px | 324px |
| page-deliveries__mobile__default | `h2`[0] | box.y | 591px | 487px |
| page-deliveries__mobile__default | `button` | count | 18 | 12 |
| page-deliveries__mobile__default | `button.primary` | count | 2 | 1 |
| page-deliveries__mobile__default | `input` | count | 1 | 0 |
| page-deliveries__mobile__default | `label` | count | 1 | 0 |
| page-deliveries__mobile__default | `.panel`[0] | height | 910px | 110.5px |
| page-deliveries__mobile__default | `.panel`[0] | box.y | 558px | 470px |
| page-deliveries__mobile__default | `.notice` | count | 2 | 1 |
| page-deliveries__mobile__default | `.badge` | count | 1 | 0 |
| page-deliveries__mobile__default | `.row` | count | 1 | 0 |
| page-deliveries__mobile__default | `footer`[0] | box.y | 1488px | 600px |
| page-deliveries__mobile__hover-primary | `body`[0] | height | 1588.19px | 700.188px |
| page-deliveries__mobile__hover-primary | `h2`[0] | width | 235.688px | 324px |
| page-deliveries__mobile__hover-primary | `h2`[0] | box.y | 591px | 487px |
| page-deliveries__mobile__hover-primary | `button` | count | 18 | 12 |
| page-deliveries__mobile__hover-primary | `button.primary` | count | 2 | 1 |
| page-deliveries__mobile__hover-primary | `input` | count | 1 | 0 |
| page-deliveries__mobile__hover-primary | `label` | count | 1 | 0 |
| page-deliveries__mobile__hover-primary | `.panel`[0] | height | 910px | 110.5px |
| page-deliveries__mobile__hover-primary | `.panel`[0] | box.y | 558px | 470px |
| page-deliveries__mobile__hover-primary | `.notice` | count | 2 | 1 |
| page-deliveries__mobile__hover-primary | `.badge` | count | 1 | 0 |
| page-deliveries__mobile__hover-primary | `.row` | count | 1 | 0 |
| page-deliveries__mobile__hover-primary | `footer`[0] | box.y | 1488px | 600px |
| page-deliveries__mobile__hover-nav | `body`[0] | height | 1588.19px | 700.188px |
| page-deliveries__mobile__hover-nav | `h2`[0] | width | 235.688px | 324px |
| page-deliveries__mobile__hover-nav | `h2`[0] | box.y | 591px | 487px |
| page-deliveries__mobile__hover-nav | `button` | count | 18 | 12 |
| page-deliveries__mobile__hover-nav | `button.primary` | count | 2 | 1 |
| page-deliveries__mobile__hover-nav | `input` | count | 1 | 0 |
| page-deliveries__mobile__hover-nav | `label` | count | 1 | 0 |
| page-deliveries__mobile__hover-nav | `.panel`[0] | height | 910px | 110.5px |
| page-deliveries__mobile__hover-nav | `.panel`[0] | box.y | 558px | 470px |
| page-deliveries__mobile__hover-nav | `.notice` | count | 2 | 1 |
| page-deliveries__mobile__hover-nav | `.badge` | count | 1 | 0 |
| page-deliveries__mobile__hover-nav | `.row` | count | 1 | 0 |
| page-deliveries__mobile__hover-nav | `footer`[0] | box.y | 1488px | 600px |
| page-deliveries__mobile__focus-nav | `body`[0] | height | 1588.19px | 700.188px |
| page-deliveries__mobile__focus-nav | `h2`[0] | width | 235.688px | 324px |
| page-deliveries__mobile__focus-nav | `h2`[0] | box.y | 591px | 487px |
| page-deliveries__mobile__focus-nav | `button` | count | 18 | 12 |
| page-deliveries__mobile__focus-nav | `button.primary` | count | 2 | 1 |
| page-deliveries__mobile__focus-nav | `input` | count | 1 | 0 |
| page-deliveries__mobile__focus-nav | `label` | count | 1 | 0 |
| page-deliveries__mobile__focus-nav | `.panel`[0] | height | 910px | 110.5px |
| page-deliveries__mobile__focus-nav | `.panel`[0] | box.y | 558px | 470px |
| page-deliveries__mobile__focus-nav | `.notice` | count | 2 | 1 |
| page-deliveries__mobile__focus-nav | `.badge` | count | 1 | 0 |
| page-deliveries__mobile__focus-nav | `.row` | count | 1 | 0 |
| page-deliveries__mobile__focus-nav | `footer`[0] | box.y | 1488px | 600px |
| page-received-and-due__mobile__default | `body`[0] | height | 1701.19px | 722.688px |
| page-received-and-due__mobile__default | `h2` | count | 2 | 1 |
| page-received-and-due__mobile__default | `button` | count | 13 | 12 |
| page-received-and-due__mobile__default | `button.primary` | count | 2 | 1 |
| page-received-and-due__mobile__default | `input` | count | 4 | 0 |
| page-received-and-due__mobile__default | `select` | count | 2 | 0 |
| page-received-and-due__mobile__default | `label` | count | 6 | 0 |
| page-received-and-due__mobile__default | `.panel` | count | 2 | 1 |
| page-received-and-due__mobile__default | `.notice` | count | 2 | 1 |
| page-received-and-due__mobile__default | `footer`[0] | box.y | 1601px | 623px |
| page-received-and-due__mobile__hover-primary | `body`[0] | height | 1701.19px | 722.688px |
| page-received-and-due__mobile__hover-primary | `h2` | count | 2 | 1 |
| page-received-and-due__mobile__hover-primary | `button` | count | 13 | 12 |
| page-received-and-due__mobile__hover-primary | `button.primary` | count | 2 | 1 |
| page-received-and-due__mobile__hover-primary | `input` | count | 4 | 0 |
| page-received-and-due__mobile__hover-primary | `select` | count | 2 | 0 |
| page-received-and-due__mobile__hover-primary | `label` | count | 6 | 0 |
| page-received-and-due__mobile__hover-primary | `.panel` | count | 2 | 1 |
| page-received-and-due__mobile__hover-primary | `.notice` | count | 2 | 1 |
| page-received-and-due__mobile__hover-primary | `footer`[0] | box.y | 1601px | 623px |
| page-received-and-due__mobile__hover-nav | `body`[0] | height | 1701.19px | 722.688px |
| page-received-and-due__mobile__hover-nav | `h2` | count | 2 | 1 |
| page-received-and-due__mobile__hover-nav | `button` | count | 13 | 12 |
| page-received-and-due__mobile__hover-nav | `button.primary` | count | 2 | 1 |
| page-received-and-due__mobile__hover-nav | `input` | count | 4 | 0 |
| page-received-and-due__mobile__hover-nav | `select` | count | 2 | 0 |
| page-received-and-due__mobile__hover-nav | `label` | count | 6 | 0 |
| page-received-and-due__mobile__hover-nav | `.panel` | count | 2 | 1 |
| page-received-and-due__mobile__hover-nav | `.notice` | count | 2 | 1 |
| page-received-and-due__mobile__hover-nav | `footer`[0] | box.y | 1601px | 623px |
| page-received-and-due__mobile__focus-nav | `body`[0] | height | 1701.19px | 722.688px |
| page-received-and-due__mobile__focus-nav | `h2` | count | 2 | 1 |
| page-received-and-due__mobile__focus-nav | `button` | count | 13 | 12 |
| page-received-and-due__mobile__focus-nav | `button.primary` | count | 2 | 1 |
| page-received-and-due__mobile__focus-nav | `input` | count | 4 | 0 |
| page-received-and-due__mobile__focus-nav | `select` | count | 2 | 0 |
| page-received-and-due__mobile__focus-nav | `label` | count | 6 | 0 |
| page-received-and-due__mobile__focus-nav | `.panel` | count | 2 | 1 |
| page-received-and-due__mobile__focus-nav | `.notice` | count | 2 | 1 |
| page-received-and-due__mobile__focus-nav | `footer`[0] | box.y | 1601px | 623px |
| page-stock__mobile__default | `body`[0] | height | 1709.69px | 700.188px |
| page-stock__mobile__default | `h2` | count | 2 | 1 |
| page-stock__mobile__default | `button` | count | 15 | 12 |
| page-stock__mobile__default | `input` | count | 1 | 0 |
| page-stock__mobile__default | `select` | count | 1 | 0 |
| page-stock__mobile__default | `label` | count | 3 | 0 |
| page-stock__mobile__default | `.panel` | count | 2 | 1 |
| page-stock__mobile__default | `.badge` | count | 1 | 0 |
| page-stock__mobile__default | `.row` | count | 2 | 0 |
| page-stock__mobile__default | `footer`[0] | box.y | 1610px | 600px |
| page-stock__mobile__hover-primary | `body`[0] | height | 1709.69px | 700.188px |
| page-stock__mobile__hover-primary | `h2` | count | 2 | 1 |
| page-stock__mobile__hover-primary | `button` | count | 15 | 12 |
| page-stock__mobile__hover-primary | `input` | count | 1 | 0 |
| page-stock__mobile__hover-primary | `select` | count | 1 | 0 |
| page-stock__mobile__hover-primary | `label` | count | 3 | 0 |
| page-stock__mobile__hover-primary | `.panel` | count | 2 | 1 |
| page-stock__mobile__hover-primary | `.badge` | count | 1 | 0 |
| page-stock__mobile__hover-primary | `.row` | count | 2 | 0 |
| page-stock__mobile__hover-primary | `footer`[0] | box.y | 1610px | 600px |
| page-stock__mobile__hover-nav | `body`[0] | height | 1709.69px | 700.188px |
| page-stock__mobile__hover-nav | `h2` | count | 2 | 1 |
| page-stock__mobile__hover-nav | `button` | count | 15 | 12 |
| page-stock__mobile__hover-nav | `input` | count | 1 | 0 |
| page-stock__mobile__hover-nav | `select` | count | 1 | 0 |
| page-stock__mobile__hover-nav | `label` | count | 3 | 0 |
| page-stock__mobile__hover-nav | `.panel` | count | 2 | 1 |
| page-stock__mobile__hover-nav | `.badge` | count | 1 | 0 |
| page-stock__mobile__hover-nav | `.row` | count | 2 | 0 |
| page-stock__mobile__hover-nav | `footer`[0] | box.y | 1610px | 600px |
| page-stock__mobile__focus-nav | `body`[0] | height | 1709.69px | 700.188px |
| page-stock__mobile__focus-nav | `h2` | count | 2 | 1 |
| page-stock__mobile__focus-nav | `button` | count | 15 | 12 |
| page-stock__mobile__focus-nav | `input` | count | 1 | 0 |
| page-stock__mobile__focus-nav | `select` | count | 1 | 0 |
| page-stock__mobile__focus-nav | `label` | count | 3 | 0 |
| page-stock__mobile__focus-nav | `.panel` | count | 2 | 1 |
| page-stock__mobile__focus-nav | `.badge` | count | 1 | 0 |
| page-stock__mobile__focus-nav | `.row` | count | 2 | 0 |
| page-stock__mobile__focus-nav | `footer`[0] | box.y | 1610px | 600px |
| page-contacts__mobile__default | `body`[0] | height | 1190.19px | 700.188px |
| page-contacts__mobile__default | `h2` | count | 2 | 1 |
| page-contacts__mobile__default | `button` | count | 14 | 12 |
| page-contacts__mobile__default | `.panel` | count | 2 | 1 |
| page-contacts__mobile__default | `.badge` | count | 1 | 0 |
| page-contacts__mobile__default | `.row` | count | 2 | 0 |
| page-contacts__mobile__default | `footer`[0] | box.y | 1090px | 600px |
| page-contacts__mobile__hover-primary | `body`[0] | height | 1190.19px | 700.188px |
| page-contacts__mobile__hover-primary | `h2` | count | 2 | 1 |
| page-contacts__mobile__hover-primary | `button` | count | 14 | 12 |
| page-contacts__mobile__hover-primary | `.panel` | count | 2 | 1 |
| page-contacts__mobile__hover-primary | `.badge` | count | 1 | 0 |
| page-contacts__mobile__hover-primary | `.row` | count | 2 | 0 |
| page-contacts__mobile__hover-primary | `footer`[0] | box.y | 1090px | 600px |
| page-contacts__mobile__hover-nav | `body`[0] | height | 1190.19px | 700.188px |
| page-contacts__mobile__hover-nav | `h2` | count | 2 | 1 |
| page-contacts__mobile__hover-nav | `button` | count | 14 | 12 |
| page-contacts__mobile__hover-nav | `.panel` | count | 2 | 1 |
| page-contacts__mobile__hover-nav | `.badge` | count | 1 | 0 |
| page-contacts__mobile__hover-nav | `.row` | count | 2 | 0 |
| page-contacts__mobile__hover-nav | `footer`[0] | box.y | 1090px | 600px |
| page-contacts__mobile__focus-nav | `body`[0] | height | 1190.19px | 700.188px |
| page-contacts__mobile__focus-nav | `h2` | count | 2 | 1 |
| page-contacts__mobile__focus-nav | `button` | count | 14 | 12 |
| page-contacts__mobile__focus-nav | `.panel` | count | 2 | 1 |
| page-contacts__mobile__focus-nav | `.badge` | count | 1 | 0 |
| page-contacts__mobile__focus-nav | `.row` | count | 2 | 0 |
| page-contacts__mobile__focus-nav | `footer`[0] | box.y | 1090px | 600px |
| page-activity-history__mobile__default | `body`[0] | height | 1137.69px | 700.188px |
| page-activity-history__mobile__default | `button` | count | 13 | 12 |
| page-activity-history__mobile__default | `.panel`[0] | height | 548px | 110.5px |
| page-activity-history__mobile__default | `footer`[0] | box.y | 1038px | 600px |
| page-activity-history__mobile__hover-primary | `body`[0] | height | 1137.69px | 700.188px |
| page-activity-history__mobile__hover-primary | `button` | count | 13 | 12 |
| page-activity-history__mobile__hover-primary | `.panel`[0] | height | 548px | 110.5px |
| page-activity-history__mobile__hover-primary | `footer`[0] | box.y | 1038px | 600px |
| page-activity-history__mobile__hover-nav | `body`[0] | height | 1137.69px | 700.188px |
| page-activity-history__mobile__hover-nav | `button` | count | 13 | 12 |
| page-activity-history__mobile__hover-nav | `.panel`[0] | height | 548px | 110.5px |
| page-activity-history__mobile__hover-nav | `footer`[0] | box.y | 1038px | 600px |
| page-activity-history__mobile__focus-nav | `body`[0] | height | 1137.69px | 700.188px |
| page-activity-history__mobile__focus-nav | `button` | count | 13 | 12 |
| page-activity-history__mobile__focus-nav | `.panel`[0] | height | 548px | 110.5px |
| page-activity-history__mobile__focus-nav | `footer`[0] | box.y | 1038px | 600px |
| page-settings__mobile__default | `body`[0] | height | 1945.69px | 700.188px |
| page-settings__mobile__default | `h2` | count | 3 | 1 |
| page-settings__mobile__default | `button` | count | 17 | 12 |
| page-settings__mobile__default | `input` | count | 4 | 0 |
| page-settings__mobile__default | `label` | count | 4 | 0 |
| page-settings__mobile__default | `.panel` | count | 3 | 1 |
| page-settings__mobile__default | `.notice` | count | 2 | 1 |
| page-settings__mobile__default | `footer`[0] | box.y | 1846px | 600px |
| page-settings__mobile__hover-primary | `body`[0] | height | 1945.69px | 700.188px |
| page-settings__mobile__hover-primary | `h2` | count | 3 | 1 |
| page-settings__mobile__hover-primary | `button` | count | 17 | 12 |
| page-settings__mobile__hover-primary | `input` | count | 4 | 0 |
| page-settings__mobile__hover-primary | `label` | count | 4 | 0 |
| page-settings__mobile__hover-primary | `.panel` | count | 3 | 1 |
| page-settings__mobile__hover-primary | `.notice` | count | 2 | 1 |
| page-settings__mobile__hover-primary | `footer`[0] | box.y | 1846px | 600px |
| page-settings__mobile__hover-nav | `body`[0] | height | 1945.69px | 700.188px |
| page-settings__mobile__hover-nav | `h2` | count | 3 | 1 |
| page-settings__mobile__hover-nav | `button` | count | 17 | 12 |
| page-settings__mobile__hover-nav | `input` | count | 4 | 0 |
| page-settings__mobile__hover-nav | `label` | count | 4 | 0 |
| page-settings__mobile__hover-nav | `.panel` | count | 3 | 1 |
| page-settings__mobile__hover-nav | `.notice` | count | 2 | 1 |
| page-settings__mobile__hover-nav | `footer`[0] | box.y | 1846px | 600px |
| page-settings__mobile__focus-nav | `body`[0] | height | 1945.69px | 700.188px |
| page-settings__mobile__focus-nav | `h2` | count | 3 | 1 |
| page-settings__mobile__focus-nav | `button` | count | 17 | 12 |
| page-settings__mobile__focus-nav | `input` | count | 4 | 0 |
| page-settings__mobile__focus-nav | `label` | count | 4 | 0 |
| page-settings__mobile__focus-nav | `.panel` | count | 3 | 1 |
| page-settings__mobile__focus-nav | `.notice` | count | 2 | 1 |
| page-settings__mobile__focus-nav | `footer`[0] | box.y | 1846px | 600px |
| dialogs__mobile__new-booking | `h2` | count | 3 | 2 |
| dialogs__mobile__new-booking | `button` | count | 18 | 16 |
| dialogs__mobile__new-booking | `button.primary` | count | 2 | 1 |
| dialogs__mobile__new-booking | `input` | count | 4 | 0 |
| dialogs__mobile__new-booking | `select` | count | 6 | 0 |
| dialogs__mobile__new-booking | `label` | count | 11 | 0 |
| dialogs__mobile__new-booking | `.notice` | count | 2 | 1 |
| dialogs__mobile__new-booking | `dialog`[0] | margin-top | 45px | auto |
| dialogs__mobile__new-booking | `dialog`[0] | margin-right | 16px | auto |
| dialogs__mobile__new-booking | `dialog`[0] | margin-bottom | 45px | auto |
| dialogs__mobile__new-booking | `dialog`[0] | margin-left | 16px | auto |
| dialogs__mobile__new-booking | `dialog`[0] | width | 358px | calc(100% - 32px) |
| dialogs__mobile__new-booking | `dialog`[0] | height | 810px | fit-content |
| dialogs__mobile__new-booking | `dialog`[0] | box.x | 16px | 0px |
| dialogs__mobile__new-booking | `dialog`[0] | box.y | 45px | 0px |
| page-today__mobile-s__default | `body`[0] | height | 1355.69px | 733.188px |
| page-today__mobile-s__default | `h2`[0] | height | 60px | 30px |
| page-today__mobile-s__default | `h2`[0] | box.y | 608px | 520px |
| page-today__mobile-s__default | `button` | count | 13 | 12 |
| page-today__mobile-s__default | `input` | count | 1 | 0 |
| page-today__mobile-s__default | `label` | count | 1 | 0 |
| page-today__mobile-s__default | `.panel`[0] | height | 600.5px | 110.5px |
| page-today__mobile-s__default | `.panel`[0] | box.y | 591px | 503px |
| page-today__mobile-s__default | `.badge` | count | 2 | 0 |
| page-today__mobile-s__default | `.row` | count | 4 | 0 |
| page-today__mobile-s__default | `footer`[0] | box.y | 1256px | 633px |
| page-today__mobile-s__hover-primary | `body`[0] | height | 1355.69px | 733.188px |
| page-today__mobile-s__hover-primary | `h2`[0] | height | 60px | 30px |
| page-today__mobile-s__hover-primary | `h2`[0] | box.y | 608px | 520px |
| page-today__mobile-s__hover-primary | `button` | count | 13 | 12 |
| page-today__mobile-s__hover-primary | `input` | count | 1 | 0 |
| page-today__mobile-s__hover-primary | `label` | count | 1 | 0 |
| page-today__mobile-s__hover-primary | `.panel`[0] | height | 600.5px | 110.5px |
| page-today__mobile-s__hover-primary | `.panel`[0] | box.y | 591px | 503px |
| page-today__mobile-s__hover-primary | `.badge` | count | 2 | 0 |
| page-today__mobile-s__hover-primary | `.row` | count | 4 | 0 |
| page-today__mobile-s__hover-primary | `footer`[0] | box.y | 1256px | 633px |
| page-today__mobile-s__hover-nav | `body`[0] | height | 1355.69px | 733.188px |
| page-today__mobile-s__hover-nav | `h2`[0] | height | 60px | 30px |
| page-today__mobile-s__hover-nav | `h2`[0] | box.y | 608px | 520px |
| page-today__mobile-s__hover-nav | `button` | count | 13 | 12 |
| page-today__mobile-s__hover-nav | `input` | count | 1 | 0 |
| page-today__mobile-s__hover-nav | `label` | count | 1 | 0 |
| page-today__mobile-s__hover-nav | `.panel`[0] | height | 600.5px | 110.5px |
| page-today__mobile-s__hover-nav | `.panel`[0] | box.y | 591px | 503px |
| page-today__mobile-s__hover-nav | `.badge` | count | 2 | 0 |
| page-today__mobile-s__hover-nav | `.row` | count | 4 | 0 |
| page-today__mobile-s__hover-nav | `footer`[0] | box.y | 1256px | 633px |
| page-today__mobile-s__focus-nav | `body`[0] | height | 1355.69px | 733.188px |
| page-today__mobile-s__focus-nav | `h2`[0] | height | 60px | 30px |
| page-today__mobile-s__focus-nav | `h2`[0] | box.y | 608px | 520px |
| page-today__mobile-s__focus-nav | `button` | count | 13 | 12 |
| page-today__mobile-s__focus-nav | `input` | count | 1 | 0 |
| page-today__mobile-s__focus-nav | `label` | count | 1 | 0 |
| page-today__mobile-s__focus-nav | `.panel`[0] | height | 600.5px | 110.5px |
| page-today__mobile-s__focus-nav | `.panel`[0] | box.y | 591px | 503px |
| page-today__mobile-s__focus-nav | `.badge` | count | 2 | 0 |
| page-today__mobile-s__focus-nav | `.row` | count | 4 | 0 |
| page-today__mobile-s__focus-nav | `footer`[0] | box.y | 1256px | 633px |
| page-gold-ledger__mobile-s__default | `body`[0] | height | 1543.69px | 733.188px |
| page-gold-ledger__mobile-s__default | `h2` | count | 2 | 1 |
| page-gold-ledger__mobile-s__default | `button` | count | 15 | 12 |
| page-gold-ledger__mobile-s__default | `.panel` | count | 2 | 1 |
| page-gold-ledger__mobile-s__default | `footer`[0] | box.y | 1444px | 633px |
| page-gold-ledger__mobile-s__hover-primary | `body`[0] | height | 1543.69px | 733.188px |
| page-gold-ledger__mobile-s__hover-primary | `h2` | count | 2 | 1 |
| page-gold-ledger__mobile-s__hover-primary | `button` | count | 15 | 12 |
| page-gold-ledger__mobile-s__hover-primary | `.panel` | count | 2 | 1 |
| page-gold-ledger__mobile-s__hover-primary | `footer`[0] | box.y | 1444px | 633px |
| page-gold-ledger__mobile-s__hover-nav | `body`[0] | height | 1543.69px | 733.188px |
| page-gold-ledger__mobile-s__hover-nav | `h2` | count | 2 | 1 |
| page-gold-ledger__mobile-s__hover-nav | `button` | count | 15 | 12 |
| page-gold-ledger__mobile-s__hover-nav | `.panel` | count | 2 | 1 |
| page-gold-ledger__mobile-s__hover-nav | `footer`[0] | box.y | 1444px | 633px |
| page-gold-ledger__mobile-s__focus-nav | `body`[0] | height | 1543.69px | 733.188px |
| page-gold-ledger__mobile-s__focus-nav | `h2` | count | 2 | 1 |
| page-gold-ledger__mobile-s__focus-nav | `button` | count | 15 | 12 |
| page-gold-ledger__mobile-s__focus-nav | `.panel` | count | 2 | 1 |
| page-gold-ledger__mobile-s__focus-nav | `footer`[0] | box.y | 1444px | 633px |
| page-silver-ledger__mobile-s__default | `body`[0] | height | 1944.69px | 755.688px |
| page-silver-ledger__mobile-s__default | `h2`[0] | box.y | 755px | 542px |
| page-silver-ledger__mobile-s__default | `h3` | count | 1 | 0 |
| page-silver-ledger__mobile-s__default | `button` | count | 17 | 12 |
| page-silver-ledger__mobile-s__default | `button.primary` | count | 3 | 1 |
| page-silver-ledger__mobile-s__default | `input` | count | 4 | 0 |
| page-silver-ledger__mobile-s__default | `select` | count | 1 | 0 |
| page-silver-ledger__mobile-s__default | `label` | count | 5 | 0 |
| page-silver-ledger__mobile-s__default | `.panel` | count | 3 | 1 |
| page-silver-ledger__mobile-s__default | `.badge` | count | 1 | 0 |
| page-silver-ledger__mobile-s__default | `.stat` | count | 2 | 0 |
| page-silver-ledger__mobile-s__default | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__mobile-s__default | `.row` | count | 1 | 0 |
| page-silver-ledger__mobile-s__default | `footer`[0] | box.y | 1845px | 656px |
| page-silver-ledger__mobile-s__hover-primary | `body`[0] | height | 1944.69px | 755.688px |
| page-silver-ledger__mobile-s__hover-primary | `h2`[0] | box.y | 755px | 542px |
| page-silver-ledger__mobile-s__hover-primary | `h3` | count | 1 | 0 |
| page-silver-ledger__mobile-s__hover-primary | `button` | count | 17 | 12 |
| page-silver-ledger__mobile-s__hover-primary | `button.primary` | count | 3 | 1 |
| page-silver-ledger__mobile-s__hover-primary | `input` | count | 4 | 0 |
| page-silver-ledger__mobile-s__hover-primary | `select` | count | 1 | 0 |
| page-silver-ledger__mobile-s__hover-primary | `label` | count | 5 | 0 |
| page-silver-ledger__mobile-s__hover-primary | `.panel` | count | 3 | 1 |
| page-silver-ledger__mobile-s__hover-primary | `.badge` | count | 1 | 0 |
| page-silver-ledger__mobile-s__hover-primary | `.stat` | count | 2 | 0 |
| page-silver-ledger__mobile-s__hover-primary | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__mobile-s__hover-primary | `.row` | count | 1 | 0 |
| page-silver-ledger__mobile-s__hover-primary | `footer`[0] | box.y | 1845px | 656px |
| page-silver-ledger__mobile-s__hover-nav | `body`[0] | height | 1944.69px | 755.688px |
| page-silver-ledger__mobile-s__hover-nav | `h2`[0] | box.y | 755px | 542px |
| page-silver-ledger__mobile-s__hover-nav | `h3` | count | 1 | 0 |
| page-silver-ledger__mobile-s__hover-nav | `button` | count | 17 | 12 |
| page-silver-ledger__mobile-s__hover-nav | `button.primary` | count | 3 | 1 |
| page-silver-ledger__mobile-s__hover-nav | `input` | count | 4 | 0 |
| page-silver-ledger__mobile-s__hover-nav | `select` | count | 1 | 0 |
| page-silver-ledger__mobile-s__hover-nav | `label` | count | 5 | 0 |
| page-silver-ledger__mobile-s__hover-nav | `.panel` | count | 3 | 1 |
| page-silver-ledger__mobile-s__hover-nav | `.badge` | count | 1 | 0 |
| page-silver-ledger__mobile-s__hover-nav | `.stat` | count | 2 | 0 |
| page-silver-ledger__mobile-s__hover-nav | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__mobile-s__hover-nav | `.row` | count | 1 | 0 |
| page-silver-ledger__mobile-s__hover-nav | `footer`[0] | box.y | 1845px | 656px |
| page-silver-ledger__mobile-s__focus-nav | `body`[0] | height | 1944.69px | 755.688px |
| page-silver-ledger__mobile-s__focus-nav | `h2`[0] | box.y | 755px | 542px |
| page-silver-ledger__mobile-s__focus-nav | `h3` | count | 1 | 0 |
| page-silver-ledger__mobile-s__focus-nav | `button` | count | 17 | 12 |
| page-silver-ledger__mobile-s__focus-nav | `button.primary` | count | 3 | 1 |
| page-silver-ledger__mobile-s__focus-nav | `input` | count | 4 | 0 |
| page-silver-ledger__mobile-s__focus-nav | `select` | count | 1 | 0 |
| page-silver-ledger__mobile-s__focus-nav | `label` | count | 5 | 0 |
| page-silver-ledger__mobile-s__focus-nav | `.panel` | count | 3 | 1 |
| page-silver-ledger__mobile-s__focus-nav | `.badge` | count | 1 | 0 |
| page-silver-ledger__mobile-s__focus-nav | `.stat` | count | 2 | 0 |
| page-silver-ledger__mobile-s__focus-nav | `.eyebrow` | count | 3 | 1 |
| page-silver-ledger__mobile-s__focus-nav | `.row` | count | 1 | 0 |
| page-silver-ledger__mobile-s__focus-nav | `footer`[0] | box.y | 1845px | 656px |
| page-reference-rate-pending__mobile-s__default | `body`[0] | height | 1201.88px | 794.375px |
| page-reference-rate-pending__mobile-s__default | `button` | count | 13 | 12 |
| page-reference-rate-pending__mobile-s__default | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__mobile-s__default | `input` | count | 2 | 0 |
| page-reference-rate-pending__mobile-s__default | `label` | count | 2 | 0 |
| page-reference-rate-pending__mobile-s__default | `.panel`[0] | height | 548px | 140.5px |
| page-reference-rate-pending__mobile-s__default | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__mobile-s__default | `footer`[0] | box.y | 1102px | 694px |
| page-reference-rate-pending__mobile-s__hover-primary | `body`[0] | height | 1201.88px | 794.375px |
| page-reference-rate-pending__mobile-s__hover-primary | `button` | count | 13 | 12 |
| page-reference-rate-pending__mobile-s__hover-primary | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__mobile-s__hover-primary | `input` | count | 2 | 0 |
| page-reference-rate-pending__mobile-s__hover-primary | `label` | count | 2 | 0 |
| page-reference-rate-pending__mobile-s__hover-primary | `.panel`[0] | height | 548px | 140.5px |
| page-reference-rate-pending__mobile-s__hover-primary | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__mobile-s__hover-primary | `footer`[0] | box.y | 1102px | 694px |
| page-reference-rate-pending__mobile-s__hover-nav | `body`[0] | height | 1201.88px | 794.375px |
| page-reference-rate-pending__mobile-s__hover-nav | `button` | count | 13 | 12 |
| page-reference-rate-pending__mobile-s__hover-nav | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__mobile-s__hover-nav | `input` | count | 2 | 0 |
| page-reference-rate-pending__mobile-s__hover-nav | `label` | count | 2 | 0 |
| page-reference-rate-pending__mobile-s__hover-nav | `.panel`[0] | height | 548px | 140.5px |
| page-reference-rate-pending__mobile-s__hover-nav | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__mobile-s__hover-nav | `footer`[0] | box.y | 1102px | 694px |
| page-reference-rate-pending__mobile-s__focus-nav | `body`[0] | height | 1201.88px | 794.375px |
| page-reference-rate-pending__mobile-s__focus-nav | `button` | count | 13 | 12 |
| page-reference-rate-pending__mobile-s__focus-nav | `button.primary` | count | 2 | 1 |
| page-reference-rate-pending__mobile-s__focus-nav | `input` | count | 2 | 0 |
| page-reference-rate-pending__mobile-s__focus-nav | `label` | count | 2 | 0 |
| page-reference-rate-pending__mobile-s__focus-nav | `.panel`[0] | height | 548px | 140.5px |
| page-reference-rate-pending__mobile-s__focus-nav | `.notice` | count | 2 | 1 |
| page-reference-rate-pending__mobile-s__focus-nav | `footer`[0] | box.y | 1102px | 694px |
| page-deliveries__mobile-s__default | `body`[0] | height | 1850.69px | 755.688px |
| page-deliveries__mobile-s__default | `h2`[0] | width | 235.688px | 254px |
| page-deliveries__mobile-s__default | `h2`[0] | box.y | 647px | 542px |
| page-deliveries__mobile-s__default | `button` | count | 18 | 12 |
| page-deliveries__mobile-s__default | `button.primary` | count | 2 | 1 |
| page-deliveries__mobile-s__default | `input` | count | 1 | 0 |
| page-deliveries__mobile-s__default | `label` | count | 1 | 0 |
| page-deliveries__mobile-s__default | `.panel`[0] | height | 1117px | 110.5px |
| page-deliveries__mobile-s__default | `.panel`[0] | box.y | 614px | 525px |
| page-deliveries__mobile-s__default | `.notice` | count | 2 | 1 |
| page-deliveries__mobile-s__default | `.badge` | count | 1 | 0 |
| page-deliveries__mobile-s__default | `.row` | count | 1 | 0 |
| page-deliveries__mobile-s__default | `footer`[0] | box.y | 1751px | 656px |
| page-deliveries__mobile-s__hover-primary | `body`[0] | height | 1850.69px | 755.688px |
| page-deliveries__mobile-s__hover-primary | `h2`[0] | width | 235.688px | 254px |
| page-deliveries__mobile-s__hover-primary | `h2`[0] | box.y | 647px | 542px |
| page-deliveries__mobile-s__hover-primary | `button` | count | 18 | 12 |
| page-deliveries__mobile-s__hover-primary | `button.primary` | count | 2 | 1 |
| page-deliveries__mobile-s__hover-primary | `input` | count | 1 | 0 |
| page-deliveries__mobile-s__hover-primary | `label` | count | 1 | 0 |
| page-deliveries__mobile-s__hover-primary | `.panel`[0] | height | 1117px | 110.5px |
| page-deliveries__mobile-s__hover-primary | `.panel`[0] | box.y | 614px | 525px |
| page-deliveries__mobile-s__hover-primary | `.notice` | count | 2 | 1 |
| page-deliveries__mobile-s__hover-primary | `.badge` | count | 1 | 0 |
| page-deliveries__mobile-s__hover-primary | `.row` | count | 1 | 0 |
| page-deliveries__mobile-s__hover-primary | `footer`[0] | box.y | 1751px | 656px |
| page-deliveries__mobile-s__hover-nav | `body`[0] | height | 1850.69px | 755.688px |
| page-deliveries__mobile-s__hover-nav | `h2`[0] | width | 235.688px | 254px |
| page-deliveries__mobile-s__hover-nav | `h2`[0] | box.y | 647px | 542px |
| page-deliveries__mobile-s__hover-nav | `button` | count | 18 | 12 |
| page-deliveries__mobile-s__hover-nav | `button.primary` | count | 2 | 1 |
| page-deliveries__mobile-s__hover-nav | `input` | count | 1 | 0 |
| page-deliveries__mobile-s__hover-nav | `label` | count | 1 | 0 |
| page-deliveries__mobile-s__hover-nav | `.panel`[0] | height | 1117px | 110.5px |
| page-deliveries__mobile-s__hover-nav | `.panel`[0] | box.y | 614px | 525px |
| page-deliveries__mobile-s__hover-nav | `.notice` | count | 2 | 1 |
| page-deliveries__mobile-s__hover-nav | `.badge` | count | 1 | 0 |
| page-deliveries__mobile-s__hover-nav | `.row` | count | 1 | 0 |
| page-deliveries__mobile-s__hover-nav | `footer`[0] | box.y | 1751px | 656px |
| page-deliveries__mobile-s__focus-nav | `body`[0] | height | 1850.69px | 755.688px |
| page-deliveries__mobile-s__focus-nav | `h2`[0] | width | 235.688px | 254px |
| page-deliveries__mobile-s__focus-nav | `h2`[0] | box.y | 647px | 542px |
| page-deliveries__mobile-s__focus-nav | `button` | count | 18 | 12 |
| page-deliveries__mobile-s__focus-nav | `button.primary` | count | 2 | 1 |
| page-deliveries__mobile-s__focus-nav | `input` | count | 1 | 0 |
| page-deliveries__mobile-s__focus-nav | `label` | count | 1 | 0 |
| page-deliveries__mobile-s__focus-nav | `.panel`[0] | height | 1117px | 110.5px |
| page-deliveries__mobile-s__focus-nav | `.panel`[0] | box.y | 614px | 525px |
| page-deliveries__mobile-s__focus-nav | `.notice` | count | 2 | 1 |
| page-deliveries__mobile-s__focus-nav | `.badge` | count | 1 | 0 |
| page-deliveries__mobile-s__focus-nav | `.row` | count | 1 | 0 |
| page-deliveries__mobile-s__focus-nav | `footer`[0] | box.y | 1751px | 656px |
| page-received-and-due__mobile-s__default | `body`[0] | height | 1829.88px | 786.875px |
| page-received-and-due__mobile-s__default | `h2` | count | 2 | 1 |
| page-received-and-due__mobile-s__default | `button` | count | 13 | 12 |
| page-received-and-due__mobile-s__default | `button.primary` | count | 2 | 1 |
| page-received-and-due__mobile-s__default | `input` | count | 4 | 0 |
| page-received-and-due__mobile-s__default | `select` | count | 2 | 0 |
| page-received-and-due__mobile-s__default | `label` | count | 6 | 0 |
| page-received-and-due__mobile-s__default | `.panel` | count | 2 | 1 |
| page-received-and-due__mobile-s__default | `.notice` | count | 2 | 1 |
| page-received-and-due__mobile-s__default | `footer`[0] | box.y | 1730px | 687px |
| page-received-and-due__mobile-s__hover-primary | `body`[0] | height | 1829.88px | 786.875px |
| page-received-and-due__mobile-s__hover-primary | `h2` | count | 2 | 1 |
| page-received-and-due__mobile-s__hover-primary | `button` | count | 13 | 12 |
| page-received-and-due__mobile-s__hover-primary | `button.primary` | count | 2 | 1 |
| page-received-and-due__mobile-s__hover-primary | `input` | count | 4 | 0 |
| page-received-and-due__mobile-s__hover-primary | `select` | count | 2 | 0 |
| page-received-and-due__mobile-s__hover-primary | `label` | count | 6 | 0 |
| page-received-and-due__mobile-s__hover-primary | `.panel` | count | 2 | 1 |
| page-received-and-due__mobile-s__hover-primary | `.notice` | count | 2 | 1 |
| page-received-and-due__mobile-s__hover-primary | `footer`[0] | box.y | 1730px | 687px |
| page-received-and-due__mobile-s__hover-nav | `body`[0] | height | 1829.88px | 786.875px |
| page-received-and-due__mobile-s__hover-nav | `h2` | count | 2 | 1 |
| page-received-and-due__mobile-s__hover-nav | `button` | count | 13 | 12 |
| page-received-and-due__mobile-s__hover-nav | `button.primary` | count | 2 | 1 |
| page-received-and-due__mobile-s__hover-nav | `input` | count | 4 | 0 |
| page-received-and-due__mobile-s__hover-nav | `select` | count | 2 | 0 |
| page-received-and-due__mobile-s__hover-nav | `label` | count | 6 | 0 |
| page-received-and-due__mobile-s__hover-nav | `.panel` | count | 2 | 1 |
| page-received-and-due__mobile-s__hover-nav | `.notice` | count | 2 | 1 |
| page-received-and-due__mobile-s__hover-nav | `footer`[0] | box.y | 1730px | 687px |
| page-received-and-due__mobile-s__focus-nav | `body`[0] | height | 1829.88px | 786.875px |
| page-received-and-due__mobile-s__focus-nav | `h2` | count | 2 | 1 |
| page-received-and-due__mobile-s__focus-nav | `button` | count | 13 | 12 |
| page-received-and-due__mobile-s__focus-nav | `button.primary` | count | 2 | 1 |
| page-received-and-due__mobile-s__focus-nav | `input` | count | 4 | 0 |
| page-received-and-due__mobile-s__focus-nav | `select` | count | 2 | 0 |
| page-received-and-due__mobile-s__focus-nav | `label` | count | 6 | 0 |
| page-received-and-due__mobile-s__focus-nav | `.panel` | count | 2 | 1 |
| page-received-and-due__mobile-s__focus-nav | `.notice` | count | 2 | 1 |
| page-received-and-due__mobile-s__focus-nav | `footer`[0] | box.y | 1730px | 687px |
| page-stock__mobile-s__default | `body`[0] | height | 1834.19px | 755.688px |
| page-stock__mobile-s__default | `h2` | count | 2 | 1 |
| page-stock__mobile-s__default | `button` | count | 15 | 12 |
| page-stock__mobile-s__default | `input` | count | 1 | 0 |
| page-stock__mobile-s__default | `select` | count | 1 | 0 |
| page-stock__mobile-s__default | `label` | count | 3 | 0 |
| page-stock__mobile-s__default | `.panel` | count | 2 | 1 |
| page-stock__mobile-s__default | `.badge` | count | 1 | 0 |
| page-stock__mobile-s__default | `.row` | count | 2 | 0 |
| page-stock__mobile-s__default | `footer`[0] | box.y | 1734px | 656px |
| page-stock__mobile-s__hover-primary | `body`[0] | height | 1834.19px | 755.688px |
| page-stock__mobile-s__hover-primary | `h2` | count | 2 | 1 |
| page-stock__mobile-s__hover-primary | `button` | count | 15 | 12 |
| page-stock__mobile-s__hover-primary | `input` | count | 1 | 0 |
| page-stock__mobile-s__hover-primary | `select` | count | 1 | 0 |
| page-stock__mobile-s__hover-primary | `label` | count | 3 | 0 |
| page-stock__mobile-s__hover-primary | `.panel` | count | 2 | 1 |
| page-stock__mobile-s__hover-primary | `.badge` | count | 1 | 0 |
| page-stock__mobile-s__hover-primary | `.row` | count | 2 | 0 |
| page-stock__mobile-s__hover-primary | `footer`[0] | box.y | 1734px | 656px |
| page-stock__mobile-s__hover-nav | `body`[0] | height | 1834.19px | 755.688px |
| page-stock__mobile-s__hover-nav | `h2` | count | 2 | 1 |
| page-stock__mobile-s__hover-nav | `button` | count | 15 | 12 |
| page-stock__mobile-s__hover-nav | `input` | count | 1 | 0 |
| page-stock__mobile-s__hover-nav | `select` | count | 1 | 0 |
| page-stock__mobile-s__hover-nav | `label` | count | 3 | 0 |
| page-stock__mobile-s__hover-nav | `.panel` | count | 2 | 1 |
| page-stock__mobile-s__hover-nav | `.badge` | count | 1 | 0 |
| page-stock__mobile-s__hover-nav | `.row` | count | 2 | 0 |
| page-stock__mobile-s__hover-nav | `footer`[0] | box.y | 1734px | 656px |
| page-stock__mobile-s__focus-nav | `body`[0] | height | 1834.19px | 755.688px |
| page-stock__mobile-s__focus-nav | `h2` | count | 2 | 1 |
| page-stock__mobile-s__focus-nav | `button` | count | 15 | 12 |
| page-stock__mobile-s__focus-nav | `input` | count | 1 | 0 |
| page-stock__mobile-s__focus-nav | `select` | count | 1 | 0 |
| page-stock__mobile-s__focus-nav | `label` | count | 3 | 0 |
| page-stock__mobile-s__focus-nav | `.panel` | count | 2 | 1 |
| page-stock__mobile-s__focus-nav | `.badge` | count | 1 | 0 |
| page-stock__mobile-s__focus-nav | `.row` | count | 2 | 0 |
| page-stock__mobile-s__focus-nav | `footer`[0] | box.y | 1734px | 656px |
| page-contacts__mobile-s__default | `body`[0] | height | 1350.69px | 733.188px |
| page-contacts__mobile-s__default | `h2` | count | 2 | 1 |
| page-contacts__mobile-s__default | `button` | count | 14 | 12 |
| page-contacts__mobile-s__default | `.panel` | count | 2 | 1 |
| page-contacts__mobile-s__default | `.badge` | count | 1 | 0 |
| page-contacts__mobile-s__default | `.row` | count | 2 | 0 |
| page-contacts__mobile-s__default | `footer`[0] | box.y | 1251px | 633px |
| page-contacts__mobile-s__hover-primary | `body`[0] | height | 1350.69px | 733.188px |
| page-contacts__mobile-s__hover-primary | `h2` | count | 2 | 1 |
| page-contacts__mobile-s__hover-primary | `button` | count | 14 | 12 |
| page-contacts__mobile-s__hover-primary | `.panel` | count | 2 | 1 |
| page-contacts__mobile-s__hover-primary | `.badge` | count | 1 | 0 |
| page-contacts__mobile-s__hover-primary | `.row` | count | 2 | 0 |
| page-contacts__mobile-s__hover-primary | `footer`[0] | box.y | 1251px | 633px |
| page-contacts__mobile-s__hover-nav | `body`[0] | height | 1350.69px | 733.188px |
| page-contacts__mobile-s__hover-nav | `h2` | count | 2 | 1 |
| page-contacts__mobile-s__hover-nav | `button` | count | 14 | 12 |
| page-contacts__mobile-s__hover-nav | `.panel` | count | 2 | 1 |
| page-contacts__mobile-s__hover-nav | `.badge` | count | 1 | 0 |
| page-contacts__mobile-s__hover-nav | `.row` | count | 2 | 0 |
| page-contacts__mobile-s__hover-nav | `footer`[0] | box.y | 1251px | 633px |
| page-contacts__mobile-s__focus-nav | `body`[0] | height | 1350.69px | 733.188px |
| page-contacts__mobile-s__focus-nav | `h2` | count | 2 | 1 |
| page-contacts__mobile-s__focus-nav | `button` | count | 14 | 12 |
| page-contacts__mobile-s__focus-nav | `.panel` | count | 2 | 1 |
| page-contacts__mobile-s__focus-nav | `.badge` | count | 1 | 0 |
| page-contacts__mobile-s__focus-nav | `.row` | count | 2 | 0 |
| page-contacts__mobile-s__focus-nav | `footer`[0] | box.y | 1251px | 633px |
| page-activity-history__mobile-s__default | `body`[0] | height | 1318.88px | 764.375px |
| page-activity-history__mobile-s__default | `h2`[0] | height | 60px | 30px |
| page-activity-history__mobile-s__default | `button` | count | 13 | 12 |
| page-activity-history__mobile-s__default | `.panel`[0] | height | 665px | 110.5px |
| page-activity-history__mobile-s__default | `footer`[0] | box.y | 1219px | 664px |
| page-activity-history__mobile-s__hover-primary | `body`[0] | height | 1318.88px | 764.375px |
| page-activity-history__mobile-s__hover-primary | `h2`[0] | height | 60px | 30px |
| page-activity-history__mobile-s__hover-primary | `button` | count | 13 | 12 |
| page-activity-history__mobile-s__hover-primary | `.panel`[0] | height | 665px | 110.5px |
| page-activity-history__mobile-s__hover-primary | `footer`[0] | box.y | 1219px | 664px |
| page-activity-history__mobile-s__hover-nav | `body`[0] | height | 1318.88px | 764.375px |
| page-activity-history__mobile-s__hover-nav | `h2`[0] | height | 60px | 30px |
| page-activity-history__mobile-s__hover-nav | `button` | count | 13 | 12 |
| page-activity-history__mobile-s__hover-nav | `.panel`[0] | height | 665px | 110.5px |
| page-activity-history__mobile-s__hover-nav | `footer`[0] | box.y | 1219px | 664px |
| page-activity-history__mobile-s__focus-nav | `body`[0] | height | 1318.88px | 764.375px |
| page-activity-history__mobile-s__focus-nav | `h2`[0] | height | 60px | 30px |
| page-activity-history__mobile-s__focus-nav | `button` | count | 13 | 12 |
| page-activity-history__mobile-s__focus-nav | `.panel`[0] | height | 665px | 110.5px |
| page-activity-history__mobile-s__focus-nav | `footer`[0] | box.y | 1219px | 664px |
| page-settings__mobile-s__default | `body`[0] | height | 2115.19px | 733.188px |
| page-settings__mobile-s__default | `h2` | count | 3 | 1 |
| page-settings__mobile-s__default | `button` | count | 17 | 12 |
| page-settings__mobile-s__default | `input` | count | 4 | 0 |
| page-settings__mobile-s__default | `label` | count | 4 | 0 |
| page-settings__mobile-s__default | `.panel` | count | 3 | 1 |
| page-settings__mobile-s__default | `.notice` | count | 2 | 1 |
| page-settings__mobile-s__default | `footer`[0] | box.y | 2015px | 633px |
| page-settings__mobile-s__hover-primary | `body`[0] | height | 2115.19px | 733.188px |
| page-settings__mobile-s__hover-primary | `h2` | count | 3 | 1 |
| page-settings__mobile-s__hover-primary | `button` | count | 17 | 12 |
| page-settings__mobile-s__hover-primary | `input` | count | 4 | 0 |
| page-settings__mobile-s__hover-primary | `label` | count | 4 | 0 |
| page-settings__mobile-s__hover-primary | `.panel` | count | 3 | 1 |
| page-settings__mobile-s__hover-primary | `.notice` | count | 2 | 1 |
| page-settings__mobile-s__hover-primary | `footer`[0] | box.y | 2015px | 633px |
| page-settings__mobile-s__hover-nav | `body`[0] | height | 2115.19px | 733.188px |
| page-settings__mobile-s__hover-nav | `h2` | count | 3 | 1 |
| page-settings__mobile-s__hover-nav | `button` | count | 17 | 12 |
| page-settings__mobile-s__hover-nav | `input` | count | 4 | 0 |
| page-settings__mobile-s__hover-nav | `label` | count | 4 | 0 |
| page-settings__mobile-s__hover-nav | `.panel` | count | 3 | 1 |
| page-settings__mobile-s__hover-nav | `.notice` | count | 2 | 1 |
| page-settings__mobile-s__hover-nav | `footer`[0] | box.y | 2015px | 633px |
| page-settings__mobile-s__focus-nav | `body`[0] | height | 2115.19px | 733.188px |
| page-settings__mobile-s__focus-nav | `h2` | count | 3 | 1 |
| page-settings__mobile-s__focus-nav | `button` | count | 17 | 12 |
| page-settings__mobile-s__focus-nav | `input` | count | 4 | 0 |
| page-settings__mobile-s__focus-nav | `label` | count | 4 | 0 |
| page-settings__mobile-s__focus-nav | `.panel` | count | 3 | 1 |
| page-settings__mobile-s__focus-nav | `.notice` | count | 2 | 1 |
| page-settings__mobile-s__focus-nav | `footer`[0] | box.y | 2015px | 633px |
| dialogs__mobile-s__new-booking | `h2` | count | 3 | 2 |
| dialogs__mobile-s__new-booking | `button` | count | 18 | 16 |
| dialogs__mobile-s__new-booking | `button.primary` | count | 2 | 1 |
| dialogs__mobile-s__new-booking | `input` | count | 4 | 0 |
| dialogs__mobile-s__new-booking | `select` | count | 6 | 0 |
| dialogs__mobile-s__new-booking | `label` | count | 11 | 0 |
| dialogs__mobile-s__new-booking | `.notice` | count | 2 | 1 |
| dialogs__mobile-s__new-booking | `dialog`[0] | margin-top | 45px | auto |
| dialogs__mobile-s__new-booking | `dialog`[0] | margin-right | 16px | auto |
| dialogs__mobile-s__new-booking | `dialog`[0] | margin-bottom | 45px | auto |
| dialogs__mobile-s__new-booking | `dialog`[0] | margin-left | 16px | auto |
| dialogs__mobile-s__new-booking | `dialog`[0] | width | 288px | calc(100% - 32px) |
| dialogs__mobile-s__new-booking | `dialog`[0] | height | 810px | fit-content |
| dialogs__mobile-s__new-booking | `dialog`[0] | box.x | 16px | 0px |
| dialogs__mobile-s__new-booking | `dialog`[0] | box.y | 45px | 0px |

## Axe serious/critical (app)
None.

Images: `img/<case>.prototype.png`, `.app.png`, `.diff.png` (red = changed pixel).

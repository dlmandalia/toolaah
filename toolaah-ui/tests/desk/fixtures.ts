/**
 * The prototype's figures as `/v1/*` page items: the same items as the gate fixture
 * (tools/ui-fidelity/fixtures/v1.json), so the rendered pages can be compared with the prototype markup.
 */

export const STATUS_ITEMS: Record<string, unknown>[] = [
  {
    "kind": "position",
    "commodity_code": "gold",
    "unit_code": "kg",
    "remaining_nominal": "2.400",
    "sales_nominal": "1.400",
    "purchases_nominal": "1.000"
  },
  {
    "kind": "position",
    "commodity_code": "silver",
    "unit_code": "kg",
    "remaining_nominal": "180.000",
    "sales_nominal": "120",
    "purchases_nominal": "60"
  },
  {
    "kind": "desk",
    "awaiting_receipt_count": 3,
    "sales_count": 4,
    "purchases_count": 2
  },
  {
    "kind": "booking_party",
    "nickname": "Shree Metals",
    "legal_names": [
      "Shree Metals Pvt Ltd"
    ]
  },
  {
    "kind": "booking_party",
    "nickname": "Western Refiners",
    "legal_names": [
      "Western Refiners Ltd"
    ]
  },
  {
    "kind": "ledger_booking",
    "commodity_code": "gold",
    "direction": "SALE",
    "party_name": "Shree Metals Pvt Ltd",
    "nickname": "Shree Metals",
    "booking_ref": "BK-G-1040",
    "booking_date": "2026-11-07",
    "unit_code": "kg",
    "booked_nominal": "1.000",
    "selected_nominal": "0.200",
    "confirmed_nominal": "0.000",
    "available_nominal": "0.800",
    "rate_basis": "10g",
    "reference_rate_paise": "14250000",
    "premium_paise": "-50000",
    "pricing_status": "Pricing fixed",
    "pricing_tone": "ok",
    "receipt_status": "Customer receipt pending",
    "planned_units": 10,
    "planned_unit": "100g"
  },
  {
    "kind": "ledger_booking",
    "commodity_code": "gold",
    "direction": "PURCHASE",
    "party_name": "Western Refiners Ltd",
    "nickname": "Western Refiners",
    "booking_ref": "BK-P-309",
    "booking_date": "2026-11-07",
    "unit_code": "kg",
    "booked_nominal": "1.000",
    "selected_nominal": "0.000",
    "confirmed_nominal": "0.000",
    "available_nominal": "1.000",
    "rate_basis": "10g",
    "reference_rate_paise": "14250000",
    "premium_paise": "-60000",
    "pricing_status": "Pricing fixed",
    "pricing_tone": "ok",
    "receipt_status": "Supplier receipt pending",
    "planned_units": 10,
    "planned_unit": "100g"
  },
  {
    "kind": "ledger_booking",
    "commodity_code": "silver",
    "direction": "SALE",
    "party_name": "Shree Metals Pvt Ltd",
    "nickname": "Shree Metals",
    "booking_ref": "BK-S-1042",
    "booking_date": "2026-11-07",
    "unit_code": "kg",
    "booked_nominal": "120.000",
    "selected_nominal": "30.000",
    "confirmed_nominal": "0.000",
    "available_nominal": "90.000",
    "rate_basis": "kg",
    "reference_rate_paise": "9400000",
    "premium_paise": "60000",
    "pricing_status": "Pricing fixed",
    "pricing_tone": "ok",
    "receipt_status": "Customer receipt pending",
    "planned_units": 4,
    "planned_unit": "30kg peti"
  },
  {
    "kind": "weight_account",
    "commodity_code": "silver",
    "account_side": "CUSTOMER",
    "party_name": "Shree Metals Pvt Ltd",
    "balance_nominal": "0.600",
    "unit_code": "kg",
    "history": [
      {
        "date": "2026-11-06",
        "detail": "Delivery DL-2038 · +0.600kg carried"
      },
      {
        "date": "2026-11-07",
        "detail": "Draft DL-2041 · not posted"
      }
    ]
  },
  {
    "kind": "weight_account",
    "commodity_code": "silver",
    "account_side": "SUPPLIER",
    "party_name": "Western Refiners",
    "balance_nominal": "1.000",
    "unit_code": "kg",
    "history": []
  },
  {
    "kind": "party",
    "id": 1,
    "version": 1,
    "code": "SHREE",
    "display_name": "Shree Metals",
    "legal_entity_id": 1,
    "roles": [
      "client"
    ],
    "numbers": [
      "+91 90000 00001"
    ],
    "is_nickname": true,
    "companies": [
      {
        "legal_name": "Shree Metals Pvt Ltd",
        "relationship": "CUSTOMER",
        "note": "Legal company used on bookings, documents and weight account.",
        "open": true,
        "rows": [
          {
            "label": "Accounts",
            "address": "accounts@example.test",
            "purpose": "Delivery documents by email",
            "badge": "Preferred for delivery"
          }
        ]
      },
      {
        "legal_name": "Shree Metals Trading LLP",
        "relationship": "separate legal company",
        "note": "Separate balances and documents; resolve company before booking.",
        "open": false,
        "rows": []
      }
    ],
    "number_labels": [
      {
        "wa_number": "+91 90000 00001",
        "label": "Trade desk",
        "purpose": "Trade confirmation via WhatsApp"
      }
    ]
  },
  {
    "kind": "party",
    "id": 2,
    "version": 1,
    "code": "WESTERN",
    "display_name": "Western Refiners Ltd",
    "legal_entity_id": 2,
    "roles": [
      "supplier"
    ],
    "numbers": [],
    "is_nickname": false,
    "note": "SUPPLIER · separate weight direction and account",
    "companies": [],
    "number_labels": []
  },
  {
    "kind": "stock_bar",
    "bar_ref": "000471",
    "commodity_code": "silver",
    "unit_code": "kg",
    "actual_weight": "31.000",
    "available": true,
    "purity": "999",
    "logistics_name": "Secure Logistics",
    "reserve_for": "DL-2041"
  },
  {
    "kind": "stock_bar",
    "bar_ref": "000472",
    "commodity_code": "silver",
    "unit_code": "kg",
    "actual_weight": "29.800",
    "available": false,
    "detail": "Supplier DO received only",
    "badge": "Not available"
  },
  {
    "kind": "business_settings",
    "timezone": "Asia/Kolkata",
    "gst_percent": "3",
    "tds_percent": "0.1",
    "effective_date": "2026-11-07"
  }
];

export const PENDING_ITEMS: Record<string, unknown>[] = [
  {
    "kind": "rate_pending",
    "booking_count": 2
  },
  {
    "kind": "delivery_ready",
    "delivery_ref": "DL-2041",
    "party_name": "Shree Metals Pvt Ltd",
    "detail": "1 silver peti"
  },
  {
    "kind": "stock_import",
    "import_count": 1,
    "detail": "Mixed gold / silver packing list"
  },
  {
    "kind": "rate_pending_booking",
    "booking_ref": "BK-S-1048",
    "party_name": "Shree Metals Pvt Ltd",
    "commodity_code": "silver",
    "unit_code": "kg",
    "unfixed_nominal": "60",
    "rate_basis": "kg",
    "premium_paise": "60000",
    "last_reference_rate_paise": "9400000"
  },
  {
    "kind": "delivery",
    "delivery_ref": "DL-2041",
    "party_name": "Shree Metals Pvt Ltd",
    "logistics_name": "Secure Logistics",
    "receipt_confirmed": false,
    "unit_code": "kg",
    "selected_nominal": "30.000",
    "selected_units": "1 peti",
    "allocated_actual": null,
    "confirmed_nominal": "0.000",
    "booking_ref": "BK-S-1042",
    "rate_basis": "kg",
    "reference_rate_paise": "9400000",
    "premium_paise": "60000",
    "amount_left_paise": "163800000",
    "amount_as_of": "2026-11-07T13:15:00+05:30",
    "shortfall_decision_recorded": false,
    "account_side": "CUSTOMER",
    "opening_weight": "0.600",
    "nominal_weight": "30.000",
    "actual_weight": "31.000",
    "bar_ref": "000471"
  },
  {
    "kind": "supplier_receipt",
    "party_name": "Western Refiners Ltd",
    "account_side": "SUPPLIER",
    "booking_ref": "BK-P-310",
    "unit_code": "kg",
    "rate_basis": "kg",
    "nominal_weight": "30.000",
    "actual_weight": "29.000"
  }
];

export const EVENT_ITEMS: Record<string, unknown>[] = [
  {
    "kind": "activity",
    "business_date": "2026-11-07",
    "at": "2026-11-07T10:20:00+05:30",
    "title": "Sale BK-S-1042",
    "detail": "Shree Metals Pvt Ltd · Silver 120kg nominal",
    "badge": "Reference Rate fixed",
    "badge_tone": "ok"
  },
  {
    "kind": "activity",
    "business_date": "2026-11-07",
    "at": "2026-11-07T11:05:00+05:30",
    "title": "Purchase BK-P-309",
    "detail": "Western Refiners Ltd · Gold 1kg nominal",
    "badge": "Receipt pending",
    "badge_tone": "amber"
  },
  {
    "kind": "activity",
    "business_date": "2026-11-07",
    "at": "2026-11-07T12:40:00+05:30",
    "title": "Customer receipt",
    "detail": "Manually recorded; related BK-S-1042",
    "amount_paise": "120000000"
  },
  {
    "kind": "activity",
    "business_date": "2026-11-07",
    "at": "2026-11-07T13:00:00+05:30",
    "title": "Supplier payment",
    "detail": "Manual operational entry",
    "amount_paise": "50000000"
  },
  {
    "kind": "money_entry",
    "at": "2026-11-07T13:15:00+05:30",
    "entry_type": "remaining",
    "amount_paise": "163800000"
  },
  {
    "kind": "money_entry",
    "at": "2026-11-07T12:40:00+05:30",
    "entry_type": "customer_receipt",
    "amount_paise": "120000000",
    "booking_ref": "BK-S-1042"
  },
  {
    "kind": "audit",
    "delivery_ref": "DL-2041",
    "ref": "BK-S-1042",
    "action": "booking created",
    "actor": "operator",
    "source": "API",
    "request_id": "demo-001"
  }
];

export const DASHBOARD_ITEMS: Record<string, unknown>[] = [
  {
    "party_id": "1",
    "party_name": "Shree Metals Pvt Ltd",
    "period": "2026-11",
    "commodity_code": "silver",
    "unit_code": "kg",
    "net_qty_e4": "1200000",
    "net_value": "1135200000"
  },
  {
    "party_id": "2",
    "party_name": "Western Refiners Ltd",
    "period": "2026-11",
    "commodity_code": "gold",
    "unit_code": "kg",
    "net_qty_e4": "-10000",
    "net_value": "-1419000000"
  }
];

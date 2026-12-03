import type { DashboardRow } from "../../src/screens/dashboard";

/** Typed stand-in for `GET /dashboard` rows (open contract, ruling 27-11). */
export const DASHBOARD_FIXTURE: DashboardRow[] = [
  {
    party_id: "p-1",
    party_name: "Shree Metals Pvt Ltd",
    period: "2026-03",
    commodity_code: "gold",
    unit_code: "g",
    net_qty_e4: "1000000",
    net_value: "1425000000",
  },
  {
    party_id: "p-1",
    party_name: "Shree Metals Pvt Ltd",
    period: "2026-03",
    commodity_code: "silver",
    unit_code: "kg",
    net_qty_e4: "1205000",
    net_value: "1128000000",
  },
  {
    party_id: "p-2",
    party_name: "Western Refiners Ltd",
    period: "2026-04",
    commodity_code: "silver",
    unit_code: "kg",
    net_qty_e4: "600001",
    net_value: "5640000000",
  },
  {
    party_id: "p-1",
    party_name: "Shree Metals Pvt Ltd",
    period: "2026-04",
    commodity_code: "gold",
    unit_code: "g",
    net_qty_e4: "-2500",
    net_value: "-50000",
  },
  {
    party_id: "p-1",
    party_name: "Shree Metals Pvt Ltd",
    period: "2026-04",
    commodity_code: "gold",
    unit_code: "g",
    net_qty_e4: "3",
    net_value: "1",
  },
  {
    party_id: "p-2",
    party_name: "Western Refiners Ltd",
    period: "2026-05",
    commodity_code: "silver",
    unit_code: "kg",
    net_qty_e4: "-100000",
    net_value: "-940000000",
  },
];

/** Page 1 ends with `next_cursor: "c2"`, page 2 with `null`. */
export const PAGE_1 = { items: DASHBOARD_FIXTURE.slice(0, 3), next_cursor: "c2" };
export const PAGE_2 = { items: DASHBOARD_FIXTURE.slice(3), next_cursor: null };

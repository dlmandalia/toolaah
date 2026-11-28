import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { DashboardScreen } from "../../src/screens/dashboard";
import { DASHBOARD_FIXTURE, PAGE_1, PAGE_2 } from "./fixture";
import { bodyRows, fixtureSum, type GetDashboardReq } from "./helpers";

afterEach(cleanup);

async function renderTwoPages() {
  const getDashboard = vi.fn(async (req: GetDashboardReq) =>
    req.cursor === "c2" ? { status: 200, body: PAGE_2 } : { status: 200, body: PAGE_1 },
  );
  const view = render(<DashboardScreen getDashboard={getDashboard} />);
  await screen.findByRole("table");
  return { ...view, getDashboard };
}

describe("AT-FR-33-a", () => {
  it("shows every fixture row once as a month row with its period as given", async () => {
    const { container } = await renderTwoPages();
    const months = bodyRows(container).filter((r) => r.kind === "month");
    expect(months).toHaveLength(DASHBOARD_FIXTURE.length);
    for (const f of DASHBOARD_FIXTURE) {
      const hits = months.filter(
        (m) =>
          m.cells[0] === f.party_name &&
          m.cells[1] === f.period &&
          m.cells[2] === f.commodity_code &&
          m.cells[3] === f.unit_code,
      );
      expect(hits.length).toBeGreaterThan(0);
    }
    expect(months.map((m) => m.cells[1])).toEqual([
      "2026-03",
      "2026-03",
      "2026-04",
      "2026-04",
      "2026-04",
      "2026-05",
    ]);
  });

  it("shows FY totals equal to independent BigInt sums of the fixture", async () => {
    const { container } = await renderTwoPages();
    const totals = bodyRows(container).filter((r) => r.kind === "fy-total");

    const p1Gold2526 = fixtureSum(DASHBOARD_FIXTURE, "p-1", ["2026-03"], "gold", "g");
    const p1Silver2526 = fixtureSum(DASHBOARD_FIXTURE, "p-1", ["2026-03"], "silver", "kg");
    const p1Gold2627 = fixtureSum(DASHBOARD_FIXTURE, "p-1", ["2026-04", "2026-05"], "gold", "g");
    const p2Silver2627 = fixtureSum(DASHBOARD_FIXTURE, "p-2", ["2026-04", "2026-05"], "silver", "kg");
    expect(p1Gold2526).toEqual({ qty: 1000000n, value: 1425000000n });
    expect(p1Silver2526).toEqual({ qty: 1205000n, value: 1128000000n });
    expect(p1Gold2627).toEqual({ qty: -2497n, value: -49999n });
    expect(p2Silver2627).toEqual({ qty: 500001n, value: 4700000000n });

    expect(totals.map((t) => t.cells)).toEqual([
      ["Shree Metals Pvt Ltd", "FY 25-26 total", "gold", "g", "100.0000 g", "₹1,42,50,000.00"],
      ["Shree Metals Pvt Ltd", "FY 25-26 total", "silver", "kg", "120.5000 kg", "₹1,12,80,000.00"],
      ["Shree Metals Pvt Ltd", "FY 26-27 total", "gold", "g", "−0.2497 g", "−₹499.99"],
      ["Western Refiners Ltd", "FY 26-27 total", "silver", "kg", "50.0001 kg", "₹4,70,00,000.00"],
    ]);
  });

  it("keeps gold and silver totals apart and splits totals at the FY boundary", async () => {
    const { container } = await renderTwoPages();
    const rows = bodyRows(container);
    const p1Totals = rows.filter((r) => r.kind === "fy-total" && r.cells[0] === "Shree Metals Pvt Ltd");
    const fy2526 = p1Totals.filter((r) => r.cells[1] === "FY 25-26 total");
    expect(fy2526.map((r) => r.cells[3]).sort()).toEqual(["g", "kg"]);
    expect(p1Totals.some((r) => r.cells[1] === "FY 26-27 total")).toBe(true);
  });

  it("orders parties by first appearance, FYs ascending, months as returned then totals", async () => {
    const { container } = await renderTwoPages();
    expect(bodyRows(container).map((r) => `${r.kind}|${r.cells[0]}|${r.cells[1]}|${r.cells[3]}`)).toEqual([
      "month|Shree Metals Pvt Ltd|2026-03|g",
      "month|Shree Metals Pvt Ltd|2026-03|kg",
      "fy-total|Shree Metals Pvt Ltd|FY 25-26 total|g",
      "fy-total|Shree Metals Pvt Ltd|FY 25-26 total|kg",
      "month|Shree Metals Pvt Ltd|2026-04|g",
      "month|Shree Metals Pvt Ltd|2026-04|g",
      "fy-total|Shree Metals Pvt Ltd|FY 26-27 total|g",
      "month|Western Refiners Ltd|2026-04|kg",
      "month|Western Refiners Ltd|2026-05|kg",
      "fy-total|Western Refiners Ltd|FY 26-27 total|kg",
    ]);
  });

  it("wraps FY total row text in strong", async () => {
    const { container } = await renderTwoPages();
    const total = container.querySelector('tr[data-row="fy-total"]');
    expect(total).not.toBeNull();
    for (const td of Array.from(total!.querySelectorAll("td"))) {
      expect(td.querySelector("strong")?.textContent).toBe(td.textContent);
    }
  });
});

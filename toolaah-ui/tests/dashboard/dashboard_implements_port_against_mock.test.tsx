import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  DashboardScreen,
  formatQty,
  formatValue,
  fyOf,
  parseDashboardPage,
  type DashboardRow,
} from "../../src/screens/dashboard";
import DefaultDashboardScreen from "../../src/screens/dashboard";
import { PAGE_1, PAGE_2 } from "./fixture";
import { bodyRows, deferred, type GetDashboardReq, type GetDashboardRes } from "./helpers";

afterEach(cleanup);

const ROW: DashboardRow = {
  party_id: "p-9",
  party_name: "Party",
  period: "2026-04",
  commodity_code: "gold",
  unit_code: "g",
  net_qty_e4: "10000",
  net_value: "100",
};

describe("dashboard_implements_port_against_mock", () => {
  it("default export is the screen", () => {
    expect(DefaultDashboardScreen).toBe(DashboardScreen);
  });

  it("loads every page in order with limit 200 and shows loading until the last page", async () => {
    const page2 = deferred<GetDashboardRes>();
    const getDashboard = vi.fn((req: GetDashboardReq) =>
      req.cursor === "c2" ? page2.promise : Promise.resolve({ status: 200, body: PAGE_1 }),
    );
    const { container } = render(<DashboardScreen getDashboard={getDashboard} />);

    await waitFor(() => expect(getDashboard).toHaveBeenCalledTimes(2));
    expect(screen.getByRole("status").textContent).toBe("Loading dashboard");
    expect(container.querySelectorAll("tbody tr")).toHaveLength(0);

    page2.resolve({ status: 200, body: PAGE_2 });
    await screen.findByRole("table");
    expect(getDashboard).toHaveBeenCalledTimes(2);
    expect(getDashboard.mock.calls[0]).toEqual([{ limit: 200 }]);
    expect(getDashboard.mock.calls[1]).toEqual([{ cursor: "c2", limit: 200 }]);
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("shows the empty state for a single empty page", async () => {
    const getDashboard = vi.fn(async () => ({ status: 200, body: { items: [], next_cursor: null } }));
    const { container } = render(<DashboardScreen getDashboard={getDashboard} />);
    await screen.findByText("No dashboard rows yet");
    expect(container.querySelector("table")).toBeNull();
    expect(getDashboard).toHaveBeenCalledTimes(1);
  });

  it("renders the table headers in order inside the panel", async () => {
    const getDashboard = vi.fn(async () => ({ status: 200, body: { items: [ROW], next_cursor: null } }));
    const { container } = render(<DashboardScreen getDashboard={getDashboard} />);
    await screen.findByRole("table");
    const panel = container.querySelector(".panel");
    expect(panel?.querySelector("h2")?.textContent).toBe("Net position by party and period");
    const headers = Array.from(container.querySelectorAll('thead th[scope="col"]')).map((th) => th.textContent);
    expect(headers).toEqual(["Party", "Period", "Commodity", "Unit", "Net qty", "Net value"]);
  });

  it("formats qty and value exactly", async () => {
    expect(formatQty("1205000", "kg")).toBe("120.5000 kg");
    expect(formatQty("-2500", "g")).toBe("−0.2500 g");
    expect(formatQty("123456780001", "g")).toBe("1,23,45,678.0001 g");
    expect(formatValue("14250000")).toBe("₹1,42,500.00");
    expect(formatValue("-50000")).toBe("−₹500.00");
    expect(formatValue("5")).toBe("₹0.05");

    const items = [
      { ...ROW, unit_code: "kg", commodity_code: "silver", net_qty_e4: "1205000", net_value: "14250000" },
      { ...ROW, net_qty_e4: "-2500", net_value: "-50000" },
    ];
    const getDashboard = vi.fn(async () => ({ status: 200, body: { items, next_cursor: null } }));
    const { container } = render(<DashboardScreen getDashboard={getDashboard} />);
    await screen.findByRole("table");
    const months = bodyRows(container).filter((r) => r.kind === "month");
    expect(months[0].cells.slice(4)).toEqual(["120.5000 kg", "₹1,42,500.00"]);
    expect(months[1].cells.slice(4)).toEqual(["−0.2500 g", "−₹500.00"]);
  });

  it("labels FYs April to March", () => {
    expect(fyOf("2026-03")).toBe("FY 25-26");
    expect(fyOf("2026-04")).toBe("FY 26-27");
    expect(fyOf("2027-03")).toBe("FY 26-27");
    expect(fyOf("2000-01")).toBe("FY 99-00");
  });

  it("renders a hostile party name as literal text", async () => {
    const name = "<img src=x onerror=alert(1)>";
    const getDashboard = vi.fn(async () => ({
      status: 200,
      body: { items: [{ ...ROW, party_name: name }], next_cursor: null },
    }));
    const { container } = render(<DashboardScreen getDashboard={getDashboard} />);
    await screen.findByRole("table");
    expect(screen.getAllByText(name).length).toBeGreaterThan(0);
    expect(container.querySelector("img")).toBeNull();
  });

  it("has no input, select or button in the table state", async () => {
    const getDashboard = vi.fn(async () => ({ status: 200, body: { items: [ROW], next_cursor: null } }));
    const { container } = render(<DashboardScreen getDashboard={getDashboard} />);
    await screen.findByRole("table");
    expect(container.querySelectorAll("input, select, textarea, button")).toHaveLength(0);
  });

  it("parses a valid empty page and rejects bad shapes without throwing", () => {
    expect(parseDashboardPage({ items: [], next_cursor: null })).toEqual({
      ok: true,
      page: { items: [], next_cursor: null },
    });
    expect(parseDashboardPage({ items: [ROW], next_cursor: "c2" })).toEqual({
      ok: true,
      page: { items: [ROW], next_cursor: "c2" },
    });
    const { unit_code: _drop, ...noUnit } = ROW;
    const bad: unknown[] = [
      null,
      {},
      { items: [] },
      { items: [], next_cursor: 3 },
      { items: [noUnit], next_cursor: null },
      { items: [{ ...ROW, party_id: 7 }], next_cursor: null },
      { items: [{ ...ROW, net_qty_e4: "9223372036854775808" }], next_cursor: null },
      { items: [{ ...ROW, net_value: "-9223372036854775809" }], next_cursor: null },
      { items: [{ ...ROW, net_value: "1.5" }], next_cursor: null },
      { items: [{ ...ROW, period: "2026-4" }], next_cursor: null },
      { items: ["row"], next_cursor: null },
    ];
    for (const body of bad) {
      const res = parseDashboardPage(body);
      expect(res.ok).toBe(false);
      if (!res.ok) expect(res.error.kind).toBe("RESULT_SHAPE");
    }
    expect(
      parseDashboardPage({ items: [{ ...ROW, net_qty_e4: "9223372036854775807" }], next_cursor: null }).ok,
    ).toBe(true);
  });
});

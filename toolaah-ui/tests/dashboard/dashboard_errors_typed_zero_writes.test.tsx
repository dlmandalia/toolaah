import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi, type MockInstance } from "vitest";
import { callDashboard, DashboardScreen, type DashboardError } from "../../src/screens/dashboard";
import { PAGE_1 } from "./fixture";
import type { GetDashboardReq, GetDashboardRes } from "./helpers";

const problem = (status: number, code: string) => ({
  type: `urn:toolaah:err:${code}`,
  title: code,
  status,
  code,
  code_num: 3000,
  trace_id: "trace-1",
  detail: "try later",
});

const ROW = PAGE_1.items[0];

type Case = {
  name: string;
  /** Answers for page 1 and (when page 1 succeeds) page 2. */
  answer: (req: GetDashboardReq) => Promise<GetDashboardRes>;
  expected: Partial<DashboardError> & { kind: DashboardError["kind"] };
  calls: number;
};

const CASES: Case[] = [
  {
    name: "500 INTERNAL on page 1",
    answer: async () => ({ status: 500, body: problem(500, "INTERNAL") }),
    expected: { kind: "PROBLEM", status: 500, code: "INTERNAL", trace_id: "trace-1", detail: "try later" },
    calls: 1,
  },
  {
    name: "503 BUSY on page 1",
    answer: async () => ({ status: 503, body: problem(503, "BUSY") }),
    expected: { kind: "PROBLEM", status: 503, code: "BUSY" },
    calls: 1,
  },
  {
    name: "504 DEADLINE on page 1",
    answer: async () => ({ status: 504, body: problem(504, "DEADLINE") }),
    expected: { kind: "PROBLEM", status: 504, code: "DEADLINE" },
    calls: 1,
  },
  {
    name: "503 BUSY on page 2 after page 1 succeeded",
    answer: async (req) =>
      req.cursor === "c2"
        ? { status: 503, body: problem(503, "BUSY") }
        : { status: 200, body: PAGE_1 },
    expected: { kind: "PROBLEM", status: 503, code: "BUSY" },
    calls: 2,
  },
  {
    name: "rejected promise",
    answer: () => Promise.reject(new TypeError("network down")),
    expected: { kind: "NETWORK" },
    calls: 1,
  },
  {
    name: "200 body {foo:1}",
    answer: async () => ({ status: 200, body: { foo: 1 } }),
    expected: { kind: "RESULT_SHAPE" },
    calls: 1,
  },
  {
    name: "row with numeric net_value",
    answer: async () => ({ status: 200, body: { items: [{ ...ROW, net_value: 12.5 }], next_cursor: null } }),
    expected: { kind: "RESULT_SHAPE" },
    calls: 1,
  },
  {
    name: "row with period 2026-13",
    answer: async () => ({ status: 200, body: { items: [{ ...ROW, period: "2026-13" }], next_cursor: null } }),
    expected: { kind: "RESULT_SHAPE" },
    calls: 1,
  },
  {
    name: "status 418",
    answer: async () => ({ status: 418, body: {} }),
    expected: { kind: "UNEXPECTED_RESPONSE", status: 418 },
    calls: 1,
  },
  {
    name: "503 with a body that is not a Problem",
    answer: async () => ({ status: 503, body: "busy" }),
    expected: { kind: "UNEXPECTED_RESPONSE", status: 503 },
    calls: 1,
  },
];

let setItem: MockInstance;

beforeEach(() => {
  setItem = vi.spyOn(Storage.prototype, "setItem");
});

afterEach(() => {
  cleanup();
  setItem.mockRestore();
});

describe("dashboard_errors_typed_zero_writes", () => {
  for (const c of CASES) {
    it(`maps ${c.name} to ${c.expected.kind}`, async () => {
      let failingReq: GetDashboardReq = { limit: 200 };
      if (c.calls === 2) failingReq = { cursor: "c2", limit: 200 };
      const result = await callDashboard(c.answer, failingReq);
      expect(result.ok).toBe(false);
      if (!result.ok) expect(result.error).toMatchObject(c.expected);
    });

    it(`shows the error state for ${c.name}, waits for Retry, writes nothing`, async () => {
      const getDashboard = vi.fn(c.answer);
      const { container } = render(<DashboardScreen getDashboard={getDashboard} />);

      const alert = await screen.findByRole("alert");
      if (c.expected.kind === "PROBLEM" && c.expected.code) {
        expect(alert.textContent).toContain(c.expected.code);
      }
      expect(container.querySelector("table")).toBeNull();
      expect(container.querySelectorAll("tbody tr")).toHaveLength(0);
      const buttons = screen.getAllByRole("button");
      expect(buttons.map((b) => b.textContent)).toEqual(["Retry"]);
      expect(container.querySelectorAll("input, select, textarea")).toHaveLength(0);

      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });
      expect(getDashboard).toHaveBeenCalledTimes(c.calls);

      fireEvent.click(screen.getByRole("button", { name: "Retry" }));
      await waitFor(() => expect(getDashboard.mock.calls.length).toBeGreaterThan(c.calls));
      expect(getDashboard.mock.calls[c.calls]).toEqual([{ limit: 200 }]);
      await screen.findByRole("alert");

      expect(setItem).toHaveBeenCalledTimes(0);
    });
  }

  it("recovers to the table after Retry succeeds", async () => {
    let fail = true;
    const getDashboard = vi.fn(async () =>
      fail ? { status: 503, body: problem(503, "BUSY") } : { status: 200, body: { items: [ROW], next_cursor: null } },
    );
    render(<DashboardScreen getDashboard={getDashboard} />);
    await screen.findByRole("alert");
    fail = false;
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await screen.findByRole("table");
    expect(screen.queryByRole("alert")).toBeNull();
    expect(setItem).toHaveBeenCalledTimes(0);
  });
});

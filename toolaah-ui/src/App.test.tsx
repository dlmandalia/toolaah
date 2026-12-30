import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "./routes";

const NAV_LABELS = [
  "Overview",
  "Today",
  "Gold Ledger",
  "Silver Ledger",
  "Delivery Dashboard",
  "Reference Rate Pending",
  "Received & Due",
  "Stock",
  "Contacts",
  "Activity history",
  "Settings",
];

/** Synthetic `GET /v1/dashboard` rows. */
const ROWS = [
  {
    party_id: "p-9",
    party_name: "Synthetic Bullion Co",
    period: "2026-05",
    commodity_code: "gold",
    unit_code: "g",
    net_qty_e4: "250000",
    net_value: "1500000",
  },
  {
    party_id: "p-8",
    party_name: "Sample Refinery LLP",
    period: "2026-06",
    commodity_code: "silver",
    unit_code: "kg",
    net_qty_e4: "-40000",
    net_value: "-320000",
  },
];

type Call = { url: string; init: RequestInit };

function stubFetch(answer: () => Response): Call[] {
  const calls: Call[] = [];
  vi.stubGlobal("fetch", async (url: string, init: RequestInit) => {
    calls.push({ url, init });
    return answer();
  });
  return calls;
}

function json(status: number, body: unknown, type = "application/json"): Response {
  return new Response(JSON.stringify(body), { status, headers: { "Content-Type": type } });
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("App (CR-207)", () => {
  it("renders the Shell's eleven destinations in place of the W0 text-only main", async () => {
    stubFetch(() => json(200, { items: [], next_cursor: null }));
    const { container } = render(<App />);
    const nav = screen.getByRole("navigation", { name: "Main navigation" });
    expect([...nav.querySelectorAll("button")].map((b) => b.textContent)).toEqual(NAV_LABELS);
    // The W0 stub was a lone <main> holding only text; the Shell's <main> holds its header and content.
    const mains = container.querySelectorAll("main");
    expect(mains).toHaveLength(1);
    expect(mains[0].querySelector("header #title")?.textContent).toBe("Overview");
    expect(mains[0].querySelector("#content")).not.toBeNull();
    await screen.findByText("No dashboard rows yet");
  });

  it("Overview fetches /v1/dashboard with limit=200 and X-Source: ui and renders the rows", async () => {
    const calls = stubFetch(() => json(200, { items: ROWS, next_cursor: null }));
    const { container } = render(<App />);
    await screen.findByText("2026-05");
    expect(calls).toHaveLength(1);
    const { url, init } = calls[0];
    expect(url.startsWith("/v1/dashboard?")).toBe(true);
    expect(new URLSearchParams(url.slice(url.indexOf("?") + 1)).get("limit")).toBe("200");
    expect(init.method).toBe("GET");
    expect((init.headers as Record<string, string>)["X-Source"]).toBe("ui");
    const months = [...container.querySelectorAll("tbody tr[data-row=month]")].map(
      (tr) => tr.querySelector("td")?.textContent,
    );
    expect(months).toEqual(["Synthetic Bullion Co", "Sample Refinery LLP"]);
  });

  it("a 500 problem shows the dashboard error alert with Retry", async () => {
    stubFetch(() =>
      json(
        500,
        {
          type: "urn:toolaah:err:INTERNAL",
          title: "INTERNAL",
          status: 500,
          code: "INTERNAL",
          code_num: 3000,
          trace_id: "trace-synthetic",
        },
        "application/problem+json",
      ),
    );
    render(<App />);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("The dashboard could not be loaded (INTERNAL).");
    await waitFor(() => expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy());
  });
});

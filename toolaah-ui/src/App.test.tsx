import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { EVENT_ITEMS, PENDING_ITEMS, STATUS_ITEMS } from "../tests/desk/fixtures";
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

/** Synthetic `GET /v1/status` and `GET /v1/pending` items (CR-220 Overview). */
const STATUS = [
  {
    kind: "position",
    commodity_code: "gold",
    unit_code: "kg",
    remaining_nominal: "0.500",
    sales_nominal: "0.300",
    purchases_nominal: "0.200",
  },
  {
    kind: "position",
    commodity_code: "silver",
    unit_code: "kg",
    remaining_nominal: "45.000",
    sales_nominal: "30",
    purchases_nominal: "15",
  },
  { kind: "desk", awaiting_receipt_count: 1, sales_count: 2, purchases_count: 1 },
];
const PENDING = [
  { kind: "delivery_ready", delivery_ref: "DL-9001", party_name: "Synthetic Bullion Co", detail: "2 gold bars" },
];

type Call = { url: string; init: RequestInit };

function stubFetch(answer: (url: string) => Response): Call[] {
  const calls: Call[] = [];
  vi.stubGlobal("fetch", async (url: string, init: RequestInit) => {
    calls.push({ url, init });
    return answer(url);
  });
  return calls;
}

/** The gate fixture's items (tests/desk/fixtures.ts), one page per read. */
const gateItems = (url: string) =>
  json(200, {
    items: url.startsWith("/v1/status?") ? STATUS_ITEMS : url.startsWith("/v1/pending?") ? PENDING_ITEMS : EVENT_ITEMS,
    next_cursor: null,
  });

const pages = (url: string) =>
  json(200, { items: url.startsWith("/v1/status?") ? STATUS : PENDING, next_cursor: null });

function json(status: number, body: unknown, type = "application/json"): Response {
  return new Response(JSON.stringify(body), { status, headers: { "Content-Type": type } });
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("App (CR-207, CR-220, CR-222)", () => {
  it("renders the Shell's eleven destinations in place of the W0 text-only main", async () => {
    stubFetch(pages);
    const { container } = render(<App />);
    const nav = screen.getByRole("navigation", { name: "Main navigation" });
    expect([...nav.querySelectorAll("button")].map((b) => b.textContent)).toEqual(NAV_LABELS);
    // The W0 stub was a lone <main> holding only text; the Shell's <main> holds its header and content.
    const mains = container.querySelectorAll("main");
    expect(mains).toHaveLength(1);
    expect(mains[0].querySelector("header #title")?.textContent).toBe("Overview");
    expect(mains[0].querySelector("#content")).not.toBeNull();
    await screen.findByText("Needs your attention");
  });

  it("Overview fetches /v1/status and /v1/pending with limit=200 and X-Source: ui and renders them", async () => {
    const calls = stubFetch(pages);
    const { container } = render(<App />);
    await screen.findByText("DL-9001 · Ready for allocation");
    // Overview's two reads, plus the shared reads the CR-221 screens start with the app (screens/desk).
    await waitFor(() => expect(calls).toHaveLength(5));
    expect(calls.map((c) => c.url).sort()).toEqual([
      "/v1/events?limit=200",
      "/v1/pending?limit=200",
      "/v1/pending?limit=200",
      "/v1/status?limit=200",
      "/v1/status?limit=200",
    ]);
    for (const { init } of calls) {
      expect(init.method).toBe("GET");
      expect((init.headers as Record<string, string>)["X-Source"]).toBe("ui");
    }
    const cards = [...container.querySelectorAll("#content .grid > article.panel .stat")].map((e) => e.textContent);
    expect(cards).toEqual(["0.500 kg", "45.000 kg", "1"]);
    expect(screen.getByText("Synthetic Bullion Co · 2 gold bars")).toBeTruthy();
    // The FR-33 table (DashboardScreen) is no longer mounted on Overview (CR-220 Assumption 1).
    expect(container.querySelector("table")).toBeNull();
  });

  it("a 500 problem shows the Overview error alert with Retry", async () => {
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
    expect(alert.textContent).toContain("The overview could not be loaded (INTERNAL).");
    await waitFor(() => expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy());
  });

  it("every destination mounts a screen: no nav button shows Not built yet (CR-222)", async () => {
    const calls = stubFetch(gateItems);
    const { container } = render(<App />);
    await screen.findByText("Needs your attention");
    const nav = screen.getByRole("navigation", { name: "Main navigation" });
    for (const label of NAV_LABELS) {
      fireEvent.click(within(nav).getByRole("button", { name: label }));
      await waitFor(() => expect(container.querySelector("#content [role=status]")).toBeNull());
      expect(container.querySelector("#content")?.textContent, label).not.toContain("Not built yet");
      expect(container.querySelector("#content [role=alert]"), label).toBeNull();
    }
    expect(calls.every((c) => c.init.method === "GET" && c.url.startsWith("/v1/"))).toBe(true);
  });

  it("the reserve, decision, issue and receipt chain sends only GET /v1/* requests (CR-222)", async () => {
    const calls = stubFetch(gateItems);
    const { container } = render(<App />);
    const nav = screen.getByRole("navigation", { name: "Main navigation" });
    const modal = container.ownerDocument.querySelector("dialog#modal") as HTMLDialogElement;
    const inContent = (name: string) => within(container.querySelector("#content") as HTMLElement).getByRole("button", { name });
    fireEvent.click(within(nav).getByRole("button", { name: "Stock" }));
    fireEvent.click(await screen.findByRole("button", { name: "Reserve for DL-2041" }));
    fireEvent.click(within(nav).getByRole("button", { name: "Delivery Dashboard" }));
    fireEvent.click(await screen.findByRole("button", { name: "Record shortfall release decision" }));
    fireEvent.change(container.ownerDocument.getElementById("decisionReason") as HTMLElement, { target: { value: "Dealer approved" } });
    fireEvent.click(within(modal).getByRole("button", { name: "Record explicit decision" }));
    fireEvent.click(inContent("Documents"));
    fireEvent.click(within(modal).getByRole("button", { name: "Issue demo DO & pro forma" }));
    fireEvent.click(inContent("Confirm receipt"));
    fireEvent.change(container.ownerDocument.getElementById("receiptRef") as HTMLElement, { target: { value: "CONF-1" } });
    fireEvent.click(within(modal).getByRole("button", { name: "Confirm selected received bars" }));
    expect(container.querySelector("#content .badge")?.textContent).toBe("Receipt confirmed");
    fireEvent.click(within(nav).getByRole("button", { name: "Settings" }));
    fireEvent.click(await screen.findByRole("button", { name: "Create demo API key" }));
    fireEvent.click(within(modal).getByRole("button", { name: "Close" }));
    expect(container.querySelector("input[type=password]")).toBeNull();
    expect(calls.length).toBeGreaterThan(0);
    for (const { url, init } of calls) {
      expect(init.method).toBe("GET");
      expect(url.startsWith("/v1/")).toBe(true);
    }
  });
});

import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { OverviewScreen, overviewPort, parseOverview, parsePage } from "../../src/screens/overview";
import { Shell } from "../../src/shell";
import {
  json,
  PENDING_ITEMS,
  PROBLEM_500,
  PROTOTYPE_NOW,
  PROTOTYPE_OVERVIEW_HTML,
  STATUS_ITEMS,
  type Call,
} from "./fixtures";

type Answer = (url: string) => Response;

const pages: Answer = (url) => {
  if (url.startsWith("/v1/status?")) return json(200, { items: STATUS_ITEMS, next_cursor: null });
  if (url.startsWith("/v1/pending?")) return json(200, { items: PENDING_ITEMS, next_cursor: null });
  return json(404, {});
};

function stubFetch(answer: Answer): Call[] {
  const calls: Call[] = [];
  vi.stubGlobal("fetch", async (url: string, init: RequestInit) => {
    calls.push({ url, init });
    return answer(url);
  });
  return calls;
}

function Overview({ go, now }: { go: Parameters<typeof OverviewScreen>[0]["go"]; now: () => Date }) {
  return <OverviewScreen port={overviewPort} go={go} now={now} />;
}

function renderShell() {
  return render(<Shell screens={{ overview: Overview }} now={() => PROTOTYPE_NOW} />);
}

const content = (c: HTMLElement) => c.querySelector("#content") as HTMLElement;
const markup = (el: HTMLElement) => el.innerHTML.replace(/ type="button"/g, "");

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

describe("Overview (CR-220)", () => {
  it("renders the prototype's Overview markup and text from the live reads", async () => {
    stubFetch(pages);
    const { container } = renderShell();
    await screen.findByText("Needs your attention");
    expect(markup(content(container))).toBe(PROTOTYPE_OVERVIEW_HTML);
    expect(container.querySelector("header .eyebrow")?.textContent).toBe("Saturday, 7 November 2026 · IST");
  });

  it("renders from a desk item with no receipts amount and shows no manual-receipts line (ADR-052, CR-222)", async () => {
    const desk = STATUS_ITEMS.find((i) => i.kind === "desk");
    expect(Object.keys(desk ?? {})).toEqual(["kind", "awaiting_receipt_count", "sales_count", "purchases_count"]);
    stubFetch(pages);
    const { container } = renderShell();
    await screen.findByText("Daily desk");
    expect(content(container).textContent).not.toMatch(/Manual\s+receipts/);
    expect(content(container).textContent).not.toContain("₹");
    expect([...content(container).querySelectorAll(".two > .panel:last-child p")].map((p) => p.textContent)).toEqual([
      "07 Nov",
      "4 sales · 2 purchases",
    ]);
  });

  it("GETs only /v1/status and /v1/pending, limit=200, with X-Source: ui, following next_cursor", async () => {
    const calls = stubFetch((url) => {
      if (url === "/v1/status?limit=200") return json(200, { items: STATUS_ITEMS.slice(0, 1), next_cursor: "c2" });
      if (url === "/v1/status?limit=200&cursor=c2") return json(200, { items: STATUS_ITEMS.slice(1), next_cursor: null });
      return pages(url);
    });
    const { container } = renderShell();
    await screen.findByText("Needs your attention");
    expect(markup(content(container))).toBe(PROTOTYPE_OVERVIEW_HTML);
    expect(calls.map((c) => c.url).sort()).toEqual([
      "/v1/pending?limit=200",
      "/v1/status?limit=200",
      "/v1/status?limit=200&cursor=c2",
    ]);
    for (const { init } of calls) {
      expect(init.method).toBe("GET");
      expect((init.headers as Record<string, string>)["X-Source"]).toBe("ui");
    }
  });

  it("shows the loading status until both reads answer", async () => {
    stubFetch(pages);
    renderShell();
    expect(screen.getByText("Loading overview").getAttribute("role")).toBe("status");
    await screen.findByText("Daily desk");
  });

  it("a 500 problem shows the alert with Retry, and Retry loads the Overview", async () => {
    let fail = true;
    stubFetch((url) => (fail ? json(500, PROBLEM_500, "application/problem+json") : pages(url)));
    const { container } = renderShell();
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("The overview could not be loaded (INTERNAL).");
    fail = false;
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await screen.findByText("Needs your attention");
    expect(markup(content(container))).toBe(PROTOTYPE_OVERVIEW_HTML);
  });

  it("a network failure and an unexpected status show their own alerts", async () => {
    vi.stubGlobal("fetch", async () => {
      throw new TypeError("offline");
    });
    renderShell();
    expect((await screen.findByRole("alert")).textContent).toContain("The overview could not be reached.");
    cleanup();
    stubFetch(() => json(418, {}));
    renderShell();
    expect((await screen.findByRole("alert")).textContent).toContain("unexpected answer (status 418)");
  });

  it("a bad shape shows the result-shape alert", async () => {
    stubFetch((url) => (url.startsWith("/v1/status?") ? json(200, { items: [], next_cursor: null }) : pages(url)));
    renderShell();
    expect((await screen.findByRole("alert")).textContent).toContain("not in the expected shape");
  });

  it.each([
    ["Fix rates", "Reference Rate Pending"],
    ["Prepare delivery", "Deliveries"],
    ["Review import", "Stock"],
    ["Open today", "Today"],
  ])("%s switches #title to %s, as the prototype's go()", async (label, title) => {
    stubFetch(pages);
    const { container } = renderShell();
    fireEvent.click(await screen.findByRole("button", { name: label }));
    expect(container.querySelector("#title")?.textContent).toBe(title);
    expect(container.querySelector("#nav button.active")?.textContent).toBe(
      title === "Deliveries" ? "Delivery Dashboard" : title,
    );
  });

  it("the desk date comes from the Shell clock in Asia/Kolkata", async () => {
    stubFetch(pages);
    const { container } = render(
      <Shell screens={{ overview: Overview }} now={() => new Date("2026-12-31T19:00:00Z")} />,
    );
    await screen.findByText("Daily desk");
    expect(container.querySelector(".two p.stat")?.innerHTML).toBe("01 <small>Jan</small>");
  });

  it("singular counts read as the prototype's singular rows", async () => {
    stubFetch((url) =>
      url.startsWith("/v1/pending?")
        ? json(200, {
            items: [
              { kind: "rate_pending", booking_count: 1 },
              { kind: "stock_import", import_count: 2, detail: "Two lists" },
            ],
            next_cursor: null,
          })
        : pages(url),
    );
    const { container } = renderShell();
    await screen.findByText("Daily desk");
    expect([...container.querySelectorAll(".row strong")].map((s) => s.textContent)).toEqual([
      "1 booking awaits Reference Rate",
      "2 stock imports need review",
    ]);
  });
});

describe("Overview parser (CR-220)", () => {
  const ok = () => parseOverview(STATUS_ITEMS, PENDING_ITEMS);

  it("parses the fixture and skips items of other kinds", () => {
    const res = parseOverview([{ kind: "other" }, { no_kind: 1 }, ...STATUS_ITEMS], [{ kind: "x" }, ...PENDING_ITEMS]);
    expect(res.ok).toBe(true);
    expect(res).toEqual(ok());
    if (res.ok) expect(res.overview.attention.map((a) => a.kind)).toEqual(["rate_pending", "delivery_ready", "stock_import"]);
  });

  it.each<[string, unknown]>([
    ["null", null],
    ["a number", 7],
    ["an array", []],
    ["items not an array", { items: {}, next_cursor: null }],
    ["a numeric cursor", { items: [], next_cursor: 3 }],
    ["a missing cursor", { items: [] }],
  ])("parsePage rejects %s without throwing", (_name, body) => {
    const res = parsePage(body);
    expect(res.ok).toBe(false);
    if (!res.ok) expect(res.error.kind).toBe("RESULT_SHAPE");
  });

  const withStatus = (i: number, patch: Record<string, unknown>) =>
    STATUS_ITEMS.map((item, j) => (j === i ? { ...item, ...patch } : item));
  const withPending = (i: number, patch: Record<string, unknown>) =>
    PENDING_ITEMS.map((item, j) => (j === i ? { ...item, ...patch } : item));

  it.each<[string, unknown[], unknown[]]>([
    ["no gold position", STATUS_ITEMS.slice(1), PENDING_ITEMS],
    ["no silver position", [STATUS_ITEMS[0], STATUS_ITEMS[2]], PENDING_ITEMS],
    ["no desk", STATUS_ITEMS.slice(0, 2), PENDING_ITEMS],
    ["two gold positions", [STATUS_ITEMS[0], ...STATUS_ITEMS], PENDING_ITEMS],
    ["an unknown commodity", withStatus(0, { commodity_code: "platinum" }), PENDING_ITEMS],
    ["a non-decimal nominal", withStatus(0, { remaining_nominal: "2,400" }), PENDING_ITEMS],
    ["a numeric nominal", withStatus(1, { sales_nominal: 120 }), PENDING_ITEMS],
    ["an empty unit", withStatus(1, { unit_code: "" }), PENDING_ITEMS],
    ["a negative count", withStatus(2, { sales_count: -1 }), PENDING_ITEMS],
    ["a fractional count", withStatus(2, { awaiting_receipt_count: 1.5 }), PENDING_ITEMS],
    ["a string booking count", STATUS_ITEMS, withPending(0, { booking_count: "2" })],
    ["a missing delivery ref", STATUS_ITEMS, withPending(1, { delivery_ref: undefined })],
    ["a non-string detail", STATUS_ITEMS, withPending(2, { detail: null })],
    ["a non-object item", [...STATUS_ITEMS, "x"], PENDING_ITEMS],
  ])("parseOverview rejects %s without throwing", (_name, status, pending) => {
    const res = parseOverview(status, pending);
    expect(res.ok).toBe(false);
    if (!res.ok) expect(res.error.kind).toBe("RESULT_SHAPE");
  });
});

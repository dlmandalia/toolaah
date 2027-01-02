import { cleanup, fireEvent, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { parseActivities, TodayScreen } from "../../src/screens/today";
import { EVENT_ITEMS } from "../desk/fixtures";
import { canonical, content, flush, mockPort, onePage, PROBLEM_500, renderDesk } from "../desk/harness";
import { TODAY } from "../desk/prototype";

afterEach(cleanup);

const screens = { today: TodayScreen };

describe("Today (CR-221)", () => {
  it("renders the prototype's Today markup from the events read", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "today");
    await screen.findByText("Activity · selected business date");
    expect(canonical(content(container))).toBe(canonical(TODAY));
    expect(container.querySelectorAll("#content .panel .row")).toHaveLength(4);
    expect(container.querySelector<HTMLInputElement>("#content input[type=date]")?.value).toBe("2026-11-07");
  });

  it("reads only GET /events pages (limit=200, next_cursor followed) and skips unknown kinds", async () => {
    const { port, calls } = mockPort((key, req) => {
      if (key !== "events") return onePage(key, req);
      if (req.cursor === undefined) {
        return { status: 200, body: { items: [{ kind: "something_else" }, ...EVENT_ITEMS.slice(0, 2)], next_cursor: "c2" } };
      }
      return { status: 200, body: { items: EVENT_ITEMS.slice(2), next_cursor: null } };
    });
    const { container } = renderDesk(screens, port, "today");
    await screen.findByText("Activity · selected business date");
    expect(canonical(content(container))).toBe(canonical(TODAY));
    const events = calls.filter((c) => c.key === "events").map((c) => c.req);
    expect(events).toContainEqual({ limit: 200 });
    expect(events).toContainEqual({ cursor: "c2", limit: 200 });
    for (const c of calls) expect(c.req.limit).toBe(200);
  });

  it("the business date defaults to the Shell clock's Asia/Kolkata date and filters the list", async () => {
    const { port } = mockPort();
    // 01:30 IST on 8 Nov is still 7 Nov in UTC.
    const { container } = renderDesk(screens, port, "today", () => new Date("2026-11-07T20:00:00Z"));
    await screen.findByText("Activity · selected business date");
    const date = container.querySelector<HTMLInputElement>("#content input[type=date]");
    expect(date?.value).toBe("2026-11-08");
    expect(container.querySelectorAll("#content .panel .row")).toHaveLength(0);
    fireEvent.change(date as HTMLInputElement, { target: { value: "2026-11-07" } });
    expect(container.querySelectorAll("#content .panel .row")).toHaveLength(4);
    expect(screen.getByText("₹12,00,000")).toBeTruthy();
    expect(container.querySelector("#content .badge.amber")?.textContent).toBe("Receipt pending");
  });

  it("Open delivery dashboard goes to Deliveries", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "today");
    fireEvent.click(await screen.findByRole("button", { name: "Open delivery dashboard" }));
    expect(container.querySelector("#title")?.textContent).toBe("Deliveries");
  });

  it("shows loading, then an error alert with Retry that reads again", async () => {
    let fail = true;
    const { port, calls } = mockPort((key, req) => (fail ? { status: 500, body: PROBLEM_500 } : onePage(key, req)));
    renderDesk(screens, port, "today");
    expect(screen.getByText("Loading activity").getAttribute("role")).toBe("status");
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("The activity could not be loaded (INTERNAL).");
    fail = false;
    const before = calls.length;
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await screen.findByText("Activity · selected business date");
    expect(calls.length).toBeGreaterThan(before);
  });

  it("a bad item shape gives the result-shape alert", async () => {
    const { port } = mockPort((key, req) =>
      key === "events"
        ? { status: 200, body: { items: [{ kind: "activity", business_date: "7 Nov" }], next_cursor: null } }
        : onePage(key, req),
    );
    renderDesk(screens, port, "today");
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("The activity answer was not in the expected shape.");
    await flush();
  });

  it("parseActivities is pure and never throws", () => {
    expect(parseActivities(EVENT_ITEMS).ok).toBe(true);
    for (const bad of [[null], [{ kind: "activity" }], [{ ...EVENT_ITEMS[0], badge_tone: "red" }], [{ ...EVENT_ITEMS[2], amount_paise: 5 }]]) {
      const r = parseActivities(bad);
      expect(r.ok).toBe(false);
      if (!r.ok) expect(r.error.kind).toBe("RESULT_SHAPE");
    }
    expect(parseActivities([{ kind: "other", x: 1 }])).toEqual({ ok: true, value: [] });
  });
});


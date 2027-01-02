import { cleanup, fireEvent, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { ActivityHistoryScreen, parseActivityHistory, parseAudit } from "../../src/screens/activity_history";
import { EVENT_ITEMS, PENDING_ITEMS } from "../desk/fixtures";
import { canonical, content, mockPort, onePage, PROBLEM_500, renderDesk } from "../desk/harness";
import { ACTIVITY_HISTORY } from "../desk/prototype";

afterEach(cleanup);

const screens = { "activity-history": ActivityHistoryScreen };

describe("Activity history (CR-222)", () => {
  it("renders the prototype's Domain activity markup from the pending and events reads", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "activity-history");
    await screen.findByText("Domain activity · SCR-22");
    expect(canonical(content(container))).toBe(canonical(ACTIVITY_HISTORY));
  });

  it("Open delivery record goes to the Delivery Dashboard", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "activity-history");
    fireEvent.click(await screen.findByRole("button", { name: "Open delivery record" }));
    expect(container.querySelector("#title")?.textContent).toBe("Deliveries");
    expect(container.querySelector("#nav button.active")?.textContent).toBe("Delivery Dashboard");
  });

  it("lists only the audit records that name the delivery", () => {
    const other = { kind: "audit", delivery_ref: "DL-9", ref: "BK-9", action: "x", actor: "operator", source: "UI", request_id: "r" };
    const parsed = parseActivityHistory(PENDING_ITEMS, [...EVENT_ITEMS, other]);
    expect(parsed.ok && parsed.value.map((h) => [h.delivery.delivery_ref, h.audit.map((a) => a.ref)])).toEqual([
      ["DL-2041", ["BK-S-1042"]],
    ]);
  });

  it("parsers reject bad shapes without throwing", () => {
    const audit = EVENT_ITEMS.find((i) => i.kind === "audit") as Record<string, unknown>;
    for (const f of ["delivery_ref", "ref", "action", "actor", "source", "request_id"]) {
      expect(parseAudit([{ ...audit, [f]: "" }]).ok, f).toBe(false);
    }
    expect(parseActivityHistory([{ kind: "delivery" }], EVENT_ITEMS).ok).toBe(false);
  });

  it("a read error or a bad shape shows the alert", async () => {
    const { port } = mockPort(() => ({ status: 500, body: PROBLEM_500 }));
    renderDesk(screens, port, "activity-history");
    expect((await screen.findByRole("alert")).textContent).toContain("The activity history could not be loaded (INTERNAL).");
    cleanup();
    const bad = mockPort((key, req) =>
      key === "events" ? { status: 200, body: { items: [{ kind: "audit", ref: 1 }], next_cursor: null } } : onePage(key, req),
    );
    renderDesk(screens, bad.port, "activity-history");
    expect((await screen.findByRole("alert")).textContent).toContain("not in the expected shape");
  });
});

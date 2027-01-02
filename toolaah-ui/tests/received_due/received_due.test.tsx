import { cleanup, fireEvent, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { parseMoneyEntries, parseReceivedDue, ReceivedDueScreen } from "../../src/screens/received_due";
import { EVENT_ITEMS, STATUS_ITEMS } from "../desk/fixtures";
import { canonical, content, mockPort, onePage, PROBLEM_500, renderDesk } from "../desk/harness";
import { RECEIVED_DUE } from "../desk/prototype";

afterEach(cleanup);

const screens = { "received-due": ReceivedDueScreen };
const toast = (c: HTMLElement) => c.ownerDocument.querySelector("#toast") as HTMLElement;

describe("Received & Due (CR-222, prototype-only: payments are outside v1)", () => {
  it("renders the prototype's Received & Due markup from the status and events reads", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "received-due");
    await screen.findByText("Manual entry · SCR-16");
    expect(canonical(content(container))).toBe(canonical(RECEIVED_DUE));
    const history = [...content(container).querySelectorAll(".panel:nth-child(2) p")].slice(0, 2).map((p) => p.textContent);
    expect(history).toEqual(["7 Nov · 13:15Manual remaining ₹16,38,000", "7 Nov · 12:40Customer receipt ₹12,00,000"]);
  });

  it("Save manual entry only shows the prototype's toast; nothing is sent", async () => {
    const { port, calls } = mockPort();
    const { container } = renderDesk(screens, port, "received-due");
    await screen.findByText("Manual entry · SCR-16");
    const before = calls.length;
    fireEvent.submit(content(container).querySelector("form") as HTMLFormElement);
    expect(toast(container).textContent).toBe("Illustrative manual entry saved. Overall money balance is not calculated.");
    expect(calls.length).toBe(before);
  });

  it("parsers accept the fixture and reject bad shapes without throwing", () => {
    const ok = parseReceivedDue(STATUS_ITEMS, EVENT_ITEMS);
    expect(ok.ok && ok.value.legal_names).toEqual(["Shree Metals Pvt Ltd", "Western Refiners Ltd"]);
    expect(ok.ok && ok.value.entries.map((e) => [e.entry_type, e.amount_paise, e.booking_ref])).toEqual([
      ["remaining", "163800000", null],
      ["customer_receipt", "120000000", "BK-S-1042"],
    ]);
    const entry = EVENT_ITEMS.find((i) => i.kind === "money_entry") as Record<string, unknown>;
    for (const bad of [
      { ...entry, at: "13:15" },
      { ...entry, entry_type: "refund" },
      { ...entry, amount_paise: "16.5" },
      { ...entry, amount_paise: "99999999999999999999" },
      { ...entry, booking_ref: "" },
    ]) {
      expect(parseMoneyEntries([bad]).ok).toBe(false);
    }
    expect(parseReceivedDue([{ kind: "booking_party", nickname: "X", legal_names: [] }], []).ok).toBe(false);
  });

  it("with no booking on any entry the reference input starts empty", async () => {
    const { port } = mockPort((key, req) =>
      key === "events"
        ? { status: 200, body: { items: [{ kind: "money_entry", at: "2026-11-07T13:15:00+05:30", entry_type: "supplier_payment", amount_paise: "50000000" }], next_cursor: null } }
        : onePage(key, req),
    );
    const { container } = renderDesk(screens, port, "received-due");
    await screen.findByText("Manual entry · SCR-16");
    expect(content(container).querySelectorAll(".panel")[1].querySelector("p")?.textContent).toBe(
      "7 Nov · 13:15Supplier payment ₹5,00,000",
    );
    const inputs = content(container).querySelectorAll("form > label > input");
    expect((inputs[inputs.length - 1] as HTMLInputElement).value).toBe("");
  });

  it("a read error or a bad shape shows the alert", async () => {
    const { port } = mockPort(() => ({ status: 500, body: PROBLEM_500 }));
    renderDesk(screens, port, "received-due");
    expect((await screen.findByRole("alert")).textContent).toContain("could not be loaded (INTERNAL)");
    cleanup();
    const bad = mockPort((key, req) =>
      key === "events" ? { status: 200, body: { items: [{ kind: "money_entry" }], next_cursor: null } } : onePage(key, req),
    );
    renderDesk(screens, bad.port, "received-due");
    expect((await screen.findByRole("alert")).textContent).toContain("not in the expected shape");
  });
});

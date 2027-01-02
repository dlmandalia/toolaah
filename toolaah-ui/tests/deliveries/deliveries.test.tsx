import { cleanup, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { DeliveriesScreen, parseDeliveries, settleBasis } from "../../src/screens/deliveries";
import { plain } from "../../src/screens/desk";
import { PENDING_ITEMS } from "../desk/fixtures";
import { canonical, content, mockPort, onePage, PROBLEM_500, renderDesk } from "../desk/harness";
import { DELIVERIES, SETTLE_DIALOG, SHORTFALL_DIALOG } from "../desk/prototype";

afterEach(cleanup);

const screens = { deliveries: DeliveriesScreen };
const modal = (c: HTMLElement) => c.ownerDocument.querySelector("dialog#modal") as HTMLDialogElement;
const modalBody = (c: HTMLElement) => c.ownerDocument.querySelector("#modalBody") as HTMLElement;
const toast = (c: HTMLElement) => c.ownerDocument.querySelector("#toast") as HTMLElement;
const byId = <T extends HTMLElement>(c: HTMLElement, id: string) => c.ownerDocument.getElementById(id) as T;

describe("Deliveries content (CR-221, for the SCR-14 and SCR-17 dialogs)", () => {
  it("renders the prototype's Deliveries markup from the pending read", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "deliveries");
    await screen.findByText("Settle weight");
    expect(canonical(content(container))).toBe(canonical(DELIVERIES).replace("Documents </button>", "Documents</button>"));
    expect(container.querySelectorAll("#content .panel")).toHaveLength(1);
    expect(container.querySelectorAll("#content .panel .actions button")).toHaveLength(6);
  });

  it("Settle weight opens SCR-14 with the prototype's markup and projection", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "deliveries");
    fireEvent.click(await screen.findByRole("button", { name: "Settle weight" }));
    expect(modal(container).open).toBe(true);
    expect(canonical(modalBody(container))).toBe(canonical(SETTLE_DIALOG));
  });

  it("the settlement mode and inputs drive #priced and #projection like setMode()/calc()", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "deliveries");
    fireEvent.click(await screen.findByRole("button", { name: "Settle weight" }));
    const mode = byId<HTMLSelectElement>(container, "mode");
    const priced = byId<HTMLInputElement>(container, "priced");
    const rate = byId<HTMLInputElement>(container, "rate");
    const projection = () => byId(container, "projection").textContent;
    fireEvent.change(mode, { target: { value: "all" } });
    expect(priced.value).toBe("1");
    expect(priced.disabled).toBe(true);
    expect(projection()).toBe("Price 1.000kg = ₹94,600. Carry 0.000kg. Projected closing: customer owes us 0.600kg.");
    fireEvent.change(mode, { target: { value: "carry" } });
    expect(priced.value).toBe("0");
    expect(projection()).toBe("Price 0.000kg = ₹0. Carry 1.000kg. Projected closing: customer owes us 1.600kg.");
    fireEvent.change(mode, { target: { value: "part" } });
    expect(priced.value).toBe("0.4");
    expect(priced.disabled).toBe(false);
    fireEvent.change(rate, { target: { value: "0" } });
    expect(projection()).toBe("Enter priced weight between 0 and 1kg and a positive rate when pricing.");
  });

  it("Save draft settlement toasts and closes on valid input only", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "deliveries");
    fireEvent.click(await screen.findByRole("button", { name: "Settle weight" }));
    fireEvent.change(byId(container, "rate"), { target: { value: "0" } });
    fireEvent.click(within(modal(container)).getByRole("button", { name: "Save draft settlement" }));
    expect(modal(container).open).toBe(true);
    fireEvent.change(byId(container, "rate"), { target: { value: "94600" } });
    // Price all: happy-dom misreports 0.4 against step 0.001 as a step mismatch; Chromium does not.
    fireEvent.change(byId(container, "mode"), { target: { value: "all" } });
    fireEvent.click(within(modal(container)).getByRole("button", { name: "Save draft settlement" }));
    expect(toast(container).textContent).toBe("Draft treatment saved; no confirmed weight posting.");
    expect(modal(container).open).toBe(false);
  });

  it("Record shortfall release decision opens SCR-17; a blank reason keeps it open, a reason toasts", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "deliveries");
    fireEvent.click(await screen.findByRole("button", { name: "Record shortfall release decision" }));
    expect(canonical(modalBody(container))).toBe(canonical(SHORTFALL_DIALOG));
    const form = modalBody(container).querySelector("form") as HTMLFormElement;
    fireEvent.change(byId(container, "decisionReason"), { target: { value: "   " } });
    fireEvent.submit(form);
    expect(modal(container).open).toBe(true);
    fireEvent.change(byId(container, "decisionReason"), { target: { value: "Dealer approved" } });
    fireEvent.submit(form);
    expect(toast(container).textContent).toBe("Illustrative dealer decision recorded with reason and timestamp.");
    expect(modal(container).open).toBe(false);
  });

  it("Allocate bars goes to Stock and Activity history to Activity history", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "deliveries");
    fireEvent.click(await screen.findByRole("button", { name: "Allocate bars" }));
    expect(container.querySelector("#title")?.textContent).toBe("Stock");
    fireEvent.click(screen.getByRole("button", { name: "Delivery Dashboard" }));
    await screen.findByText("Settle weight");
    fireEvent.click(within(content(container)).getByRole("button", { name: "Activity history" }));
    expect(container.querySelector("#title")?.textContent).toBe("Activity history");
  });

  it("the projection basis comes from the read; errors and bad shapes show the alert", async () => {
    const parsed = parseDeliveries(PENDING_ITEMS);
    if (!parsed.ok) throw new Error("fixture");
    const basis = settleBasis(parsed.value[0]);
    expect([plain(basis.difference), plain(basis.opening), basis.debtor, basis.unit]).toEqual(["1", "0.6", "customer", "kg"]);

    const { port } = mockPort(() => ({ status: 500, body: PROBLEM_500 }));
    renderDesk(screens, port, "deliveries");
    expect((await screen.findByRole("alert")).textContent).toContain("The deliveries could not be loaded (INTERNAL).");
    cleanup();

    const bad = mockPort((key, req) =>
      key === "pending"
        ? { status: 200, body: { items: [{ kind: "delivery", delivery_ref: "X", allocated_actual: 3 }], next_cursor: null } }
        : onePage(key, req),
    );
    renderDesk(screens, bad.port, "deliveries");
    expect((await screen.findByRole("alert")).textContent).toContain("not in the expected shape");
  });
});

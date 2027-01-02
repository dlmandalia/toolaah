import { cleanup, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { DeliveriesScreen, deliveryView, parseDeliveries, settleBasis } from "../../src/screens/deliveries";
import { INITIAL_FLAGS, plain } from "../../src/screens/desk";
import { PENDING_ITEMS } from "../desk/fixtures";
import { canonical, content, mockPort, onePage, PROBLEM_500, renderDesk } from "../desk/harness";
import {
  CANCEL_DIALOG,
  DELIVERIES,
  DOCUMENTS_DIALOG,
  RECEIPT_DIALOG,
  SETTLE_DIALOG,
  SHORTFALL_DIALOG,
} from "../desk/prototype";

afterEach(cleanup);

const screens = { deliveries: DeliveriesScreen };
const modal = (c: HTMLElement) => c.ownerDocument.querySelector("dialog#modal") as HTMLDialogElement;
const modalBody = (c: HTMLElement) => c.ownerDocument.querySelector("#modalBody") as HTMLElement;
const toast = (c: HTMLElement) => c.ownerDocument.querySelector("#toast") as HTMLElement;
const byId = <T extends HTMLElement>(c: HTMLElement, id: string) => c.ownerDocument.getElementById(id) as T;

describe("Delivery Dashboard (CR-221 content, CR-222 dialogs and flags)", () => {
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

  it("parseDeliveries reads bar_ref and rejects a delivery without one", () => {
    const parsed = parseDeliveries(PENDING_ITEMS);
    expect(parsed.ok && parsed.value.map((d) => d.bar_ref)).toEqual(["000471"]);
    const noBar = PENDING_ITEMS.map((i) => (i.kind === "delivery" ? { ...i, bar_ref: "" } : i));
    const res = parseDeliveries(noBar);
    expect(res.ok).toBe(false);
    if (!res.ok) expect(res.error.reason).toContain("bar_ref");
  });

  it("deliveryView: read values while a flag is off, the session's once it is on", () => {
    const parsed = parseDeliveries(PENDING_ITEMS);
    if (!parsed.ok) throw new Error("fixture");
    const d = parsed.value[0];
    expect(deliveryView(d, INITIAL_FLAGS)).toEqual({
      reserved: false,
      allocated: null,
      approved: false,
      issued: false,
      received: false,
      confirmed_nominal: "0.000",
      treatmentChosen: false,
    });
    const all = { ...INITIAL_FLAGS, reserved: true, approved: true, issued: true, received: true, weightTreatmentChosen: true };
    expect(deliveryView(d, all)).toEqual({
      reserved: true,
      allocated: "31.000",
      approved: true,
      issued: true,
      received: true,
      confirmed_nominal: "30.000",
      treatmentChosen: true,
    });
    const read = { ...d, allocated_actual: "30.500", shortfall_decision_recorded: true, receipt_confirmed: true };
    expect(deliveryView(read, INITIAL_FLAGS)).toMatchObject({ reserved: true, allocated: "30.500", approved: true, received: true });
  });

  it("Documents opens SCR-18 with Issue disabled until reserved and approved", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "deliveries");
    fireEvent.click(await screen.findByRole("button", { name: "Documents" }));
    expect(modal(container).open).toBe(true);
    expect(canonical(modalBody(container))).toBe(canonical(DOCUMENTS_DIALOG));
    const issue = within(modal(container)).getByRole("button", { name: "Issue demo DO & pro forma" }) as HTMLButtonElement;
    expect(issue.disabled).toBe(true);
  });

  it("the shortfall decision sets approved: the notice and the Documents badge change", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "deliveries");
    fireEvent.click(await screen.findByRole("button", { name: "Record shortfall release decision" }));
    fireEvent.change(byId(container, "decisionReason"), { target: { value: "Dealer approved" } });
    fireEvent.submit(modalBody(container).querySelector("form") as HTMLFormElement);
    expect(content(container).querySelector(".notice")?.textContent).toBe(
      "Manual amount left ₹16,38,000 · as of 7 Nov, 13:15. Known shortfall: dealer decision recorded.",
    );
    fireEvent.click(screen.getByRole("button", { name: "Documents" }));
    const badges = [...modalBody(container).querySelectorAll(".steps .badge")].map((b) => [b.className, b.textContent]);
    expect(badges).toEqual([
      ["badge", "Ready"],
      ["badge amber", "Required"],
      ["badge", "Approval recorded"],
      ["badge amber", "Not chosen · warning"],
    ]);
    expect((within(modal(container)).getByRole("button", { name: "Issue demo DO & pro forma" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("a saved settlement sets weightTreatmentChosen: Documents shows Chosen in demo", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "deliveries");
    fireEvent.click(await screen.findByRole("button", { name: "Settle weight" }));
    fireEvent.change(byId(container, "mode"), { target: { value: "all" } });
    fireEvent.click(within(modal(container)).getByRole("button", { name: "Save draft settlement" }));
    fireEvent.click(screen.getByRole("button", { name: "Documents" }));
    expect(modalBody(container).querySelectorAll(".steps .badge")[3].textContent).toBe("Chosen in demo");
  });

  it("Cancellation process opens SCR-19; Record cancellation toasts each branch", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "deliveries");
    fireEvent.click(await screen.findByRole("button", { name: "Documents" }));
    fireEvent.click(within(modal(container)).getByRole("button", { name: "Cancellation process" }));
    expect(canonical(modalBody(container))).toBe(canonical(CANCEL_DIALOG));
    const record = () => fireEvent.click(within(modal(container)).getByRole("button", { name: "Record cancellation" }));
    record();
    expect(toast(container).textContent).toBe("Provide a cancellation reason.");
    fireEvent.change(byId(container, "cancelReason"), { target: { value: "  " } });
    record();
    expect(toast(container).textContent).toBe("Provide a cancellation reason.");
    fireEvent.change(byId(container, "cancelReason"), { target: { value: "Wrong bar" } });
    record();
    expect(toast(container).textContent).toBe("Accountant cancellation confirmation is required in this example.");
    expect(modal(container).open).toBe(true);
    fireEvent.click(byId(container, "accountant"));
    record();
    expect(toast(container).textContent).toBe("Demo cancellation recorded. Replacement may be prepared.");
    expect(modal(container).open).toBe(false);
  });

  it("Confirm receipt opens SCR-20 with Confirm disabled until issued", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "deliveries");
    fireEvent.click(await screen.findByRole("button", { name: "Confirm receipt" }));
    expect(modal(container).open).toBe(true);
    expect(canonical(modalBody(container))).toBe(canonical(RECEIPT_DIALOG));
    expect((byId<HTMLInputElement>(container, "barReceived")).checked).toBe(true);
    const confirm = within(modal(container)).getByRole("button", { name: "Confirm selected received bars" }) as HTMLButtonElement;
    expect(confirm.disabled).toBe(true);
  });
});

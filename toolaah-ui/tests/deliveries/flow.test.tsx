import { cleanup, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { ActivityHistoryScreen } from "../../src/screens/activity_history";
import { CancelDialog, DeliveriesScreen, parseDeliveries } from "../../src/screens/deliveries";
import { useSession } from "../../src/screens/desk";
import { StockScreen } from "../../src/screens/stock";
import { useDialog, useToast } from "../../src/components";
import { PENDING_ITEMS } from "../desk/fixtures";
import { canonical, content, mockPort, PROTOTYPE_NOW, renderDesk } from "../desk/harness";
import { ACTIVITY_HISTORY, ACTIVITY_HISTORY_DONE, DELIVERIES_DONE, STOCK, STOCK_RECEIVED, STOCK_RESERVED } from "../desk/prototype";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

const screens = { deliveries: DeliveriesScreen, stock: StockScreen, "activity-history": ActivityHistoryScreen };
const modal = (c: HTMLElement) => c.ownerDocument.querySelector("dialog#modal") as HTMLDialogElement;
const toast = (c: HTMLElement) => c.ownerDocument.querySelector("#toast") as HTMLElement;
const byId = <T extends HTMLElement>(c: HTMLElement, id: string) => c.ownerDocument.getElementById(id) as T;
const nav = (label: string) => fireEvent.click(within(screen.getByRole("navigation")).getByRole("button", { name: label }));
const inContent = (c: HTMLElement, name: string) => within(content(c)).getByRole("button", { name }) as HTMLButtonElement;
const inModal = (c: HTMLElement, name: string) => within(modal(c)).getByRole("button", { name }) as HTMLButtonElement;

/** Fails the test on any fetch: the screens read only through the mocked GET port. */
function noFetch() {
  const fetch = vi.fn(async () => {
    throw new Error("no request may be sent");
  });
  vi.stubGlobal("fetch", fetch);
  return fetch;
}

describe("the reserve, decision, issue, receipt chain across pages (CR-222 session flags)", () => {
  it("each step shows on Stock, the Delivery Dashboard and Activity history after page switches", async () => {
    const fetch = noFetch();
    const { port, calls } = mockPort();
    const { container } = renderDesk(screens, port, "stock");

    await screen.findByText("Available stock · SCR-11");
    expect(canonical(content(container))).toBe(canonical(STOCK));
    fireEvent.click(inContent(container, "Reserve for DL-2041"));
    expect(toast(container).textContent).toBe("Demo bar reserved exclusively to DL-2041.");
    expect(canonical(content(container))).toBe(canonical(STOCK_RESERVED));
    fireEvent.click(inContent(container, "Release reservation"));
    expect(toast(container).textContent).toBe("Demo reservation released.");
    fireEvent.click(inContent(container, "Reserve for DL-2041"));

    nav("Activity history");
    await screen.findByText("Domain activity · SCR-22");
    expect(content(container).querySelectorAll(".steps li")[1].textContent).toBe(
      "DL-2041 · stock allocation · bar 000471 reserved · source UI",
    );

    nav("Delivery Dashboard");
    await screen.findByText("Settle weight");
    expect(content(container).querySelectorAll(".grid strong")[1].textContent).toBe("31.000kg");
    fireEvent.click(inContent(container, "Record shortfall release decision"));
    fireEvent.change(byId(container, "decisionReason"), { target: { value: "Dealer approved" } });
    fireEvent.click(inModal(container, "Record explicit decision"));
    expect(modal(container).open).toBe(false);

    fireEvent.click(inContent(container, "Documents"));
    const issue = inModal(container, "Issue demo DO & pro forma");
    expect(issue.disabled).toBe(false);
    fireEvent.click(issue);
    expect(toast(container).textContent).toBe("Demo DO and pro forma issued. Allocation is now frozen.");
    expect(modal(container).open).toBe(false);
    expect(inContent(container, "Documents · issued")).toBeTruthy();

    nav("Stock");
    await screen.findByText("Available stock · SCR-11");
    expect(inContent(container, "Release reservation").disabled).toBe(true);
    expect(canonical(content(container))).toBe(canonical(STOCK_RECEIVED));

    nav("Delivery Dashboard");
    await screen.findByText("Settle weight");
    fireEvent.click(inContent(container, "Confirm receipt"));
    const confirm = inModal(container, "Confirm selected received bars");
    expect(confirm.disabled).toBe(false);
    fireEvent.click(confirm);
    expect(toast(container).textContent).toBe("Choose a received bar and provide a matched confirmation reference.");
    fireEvent.change(byId(container, "receiptRef"), { target: { value: "CONF-1" } });
    fireEvent.click(byId(container, "barReceived"));
    fireEvent.click(confirm);
    expect(toast(container).textContent).toBe("Choose a received bar and provide a matched confirmation reference.");
    expect(modal(container).open).toBe(true);
    fireEvent.click(byId(container, "barReceived"));
    fireEvent.click(confirm);
    expect(toast(container).textContent).toBe("Demo nominal receipt confirmed once; weight treatment remains Not chosen.");
    expect(modal(container).open).toBe(false);
    expect(canonical(content(container))).toBe(canonical(DELIVERIES_DONE));

    fireEvent.click(inContent(container, "Confirm receipt"));
    expect(toast(container).textContent).toBe("Receipt already confirmed. No additional posting.");
    expect(modal(container).open).toBe(false);
    fireEvent.click(inContent(container, "Documents · issued"));
    expect(inModal(container, "Confirmed receipt · audited correction required").disabled).toBe(true);
    fireEvent.click(inModal(container, "Close"));

    nav("Activity history");
    await screen.findByText("Domain activity · SCR-22");
    expect(canonical(content(container))).toBe(canonical(ACTIVITY_HISTORY_DONE));
    fireEvent.click(inContent(container, "Open delivery record"));
    expect(container.querySelector("#title")?.textContent).toBe("Deliveries");

    expect(fetch).not.toHaveBeenCalled();
    expect(new Set(calls.map((c) => c.key))).toEqual(new Set(["status", "pending", "events"]));
  });

  it("a recorded cancellation clears issued: Documents and the Stock button return", async () => {
    noFetch();
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "stock");
    fireEvent.click(await screen.findByRole("button", { name: "Reserve for DL-2041" }));
    nav("Delivery Dashboard");
    await screen.findByText("Settle weight");
    fireEvent.click(inContent(container, "Record shortfall release decision"));
    fireEvent.change(byId(container, "decisionReason"), { target: { value: "Dealer approved" } });
    fireEvent.click(inModal(container, "Record explicit decision"));
    fireEvent.click(inContent(container, "Documents"));
    fireEvent.click(inModal(container, "Issue demo DO & pro forma"));

    fireEvent.click(inContent(container, "Documents · issued"));
    fireEvent.click(inModal(container, "Cancellation process"));
    fireEvent.change(byId(container, "cancelReason"), { target: { value: "Wrong bar" } });
    fireEvent.click(byId(container, "accountant"));
    fireEvent.click(inModal(container, "Record cancellation"));
    expect(toast(container).textContent).toBe("Demo cancellation recorded. Replacement may be prepared.");
    expect(inContent(container, "Documents")).toBeTruthy();

    nav("Activity history");
    await screen.findByText("Domain activity · SCR-22");
    expect(content(container).querySelectorAll(".steps li")[3].textContent).toBe("DL-2041 · DO / pro forma · not issued");
    nav("Stock");
    await screen.findByText("Available stock · SCR-11");
    expect(inContent(container, "Release reservation").disabled).toBe(false);
  });

  it("a receipt after a saved settlement toasts the reviewed treatment", async () => {
    noFetch();
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "stock");
    fireEvent.click(await screen.findByRole("button", { name: "Reserve for DL-2041" }));
    nav("Delivery Dashboard");
    await screen.findByText("Settle weight");
    fireEvent.click(inContent(container, "Settle weight"));
    fireEvent.change(byId(container, "mode"), { target: { value: "all" } });
    fireEvent.click(inModal(container, "Save draft settlement"));
    fireEvent.click(inContent(container, "Record shortfall release decision"));
    fireEvent.change(byId(container, "decisionReason"), { target: { value: "Dealer approved" } });
    fireEvent.click(inModal(container, "Record explicit decision"));
    fireEvent.click(inContent(container, "Documents"));
    fireEvent.click(inModal(container, "Issue demo DO & pro forma"));
    fireEvent.click(inContent(container, "Confirm receipt"));
    fireEvent.change(byId(container, "receiptRef"), { target: { value: "CONF-1" } });
    fireEvent.click(inModal(container, "Confirm selected received bars"));
    expect(toast(container).textContent).toBe("Demo nominal receipt confirmed once; reviewed weight treatment is ready.");

    // After receipt a late settlement says so.
    fireEvent.click(inContent(container, "Settle weight"));
    fireEvent.change(byId(container, "mode"), { target: { value: "all" } });
    fireEvent.click(inModal(container, "Save draft settlement"));
    expect(toast(container).textContent).toBe("Illustrative late treatment saved; no repeat nominal completion.");
  });

  it("Record cancellation once received toasts that receipt protects stock and documents", async () => {
    const parsed = parseDeliveries(PENDING_ITEMS);
    if (!parsed.ok) throw new Error("fixture");
    const d = parsed.value[0];
    function Received() {
      const { set } = useSession();
      const dialog = useDialog();
      const show = useToast();
      return (
        <button
          type="button"
          onClick={() => {
            set({ received: true });
            dialog.open(<CancelDialog delivery={d} ui={{ close: dialog.close, toast: show, now: () => PROTOTYPE_NOW }} />);
          }}
        >
          Open
        </button>
      );
    }
    const { port } = mockPort();
    const { container } = renderDesk({ deliveries: Received }, port, "deliveries");
    fireEvent.click(screen.getByRole("button", { name: "Open" }));
    fireEvent.change(byId(container, "cancelReason"), { target: { value: "Wrong bar" } });
    fireEvent.click(inModal(container, "Record cancellation"));
    expect(toast(container).textContent).toBe("Confirmed receipt protects stock and documents.");
    expect(modal(container).open).toBe(true);
  });

  it("flags start false on a fresh mount (in memory only)", async () => {
    const storage = vi.spyOn(Storage.prototype, "setItem");
    const { port } = mockPort();
    const first = renderDesk(screens, port, "stock");
    fireEvent.click(await screen.findByRole("button", { name: "Reserve for DL-2041" }));
    first.unmount();
    const { container } = renderDesk(screens, port, "activity-history");
    await screen.findByText("Domain activity · SCR-22");
    expect(canonical(content(container))).toBe(canonical(ACTIVITY_HISTORY));
    expect(storage).not.toHaveBeenCalled();
    expect(document.cookie).toBe("");
    storage.mockRestore();
  });
});

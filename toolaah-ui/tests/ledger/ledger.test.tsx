import { cleanup, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { GoldLedgerScreen, parseLedger, SilverLedgerScreen } from "../../src/screens/ledger";
import { STATUS_ITEMS } from "../desk/fixtures";
import { canonical, content, mockPort, onePage, PROBLEM_500, renderDesk } from "../desk/harness";
import { GOLD_LEDGER, GOLD_SELECT_DIALOG, SILVER_LEDGER, WEIGHT_HISTORY_DIALOG } from "../desk/prototype";

afterEach(cleanup);

const screens = { "gold-ledger": GoldLedgerScreen, "silver-ledger": SilverLedgerScreen };

const modal = (c: HTMLElement) => c.ownerDocument.querySelector("dialog#modal") as HTMLDialogElement;
const modalBody = (c: HTMLElement) => c.ownerDocument.querySelector("#modalBody") as HTMLElement;
const toast = (c: HTMLElement) => c.ownerDocument.querySelector("#toast") as HTMLElement;

describe("Gold Ledger (CR-221)", () => {
  it("renders the prototype's Gold Ledger markup from the status read", async () => {
    const { port, calls } = mockPort();
    const { container } = renderDesk(screens, port, "gold-ledger");
    await screen.findByText("Gold sales · customer-wise");
    expect(canonical(content(container))).toBe(canonical(GOLD_LEDGER));
    expect(container.querySelectorAll("#content article.panel")).toHaveLength(2);
    for (const c of calls) expect(c.req.limit).toBe(200);
  });

  it("Select delivery opens the gold selection dialog; its save toasts and closes", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "gold-ledger");
    fireEvent.click(await screen.findByRole("button", { name: "Select delivery" }));
    expect(modal(container).open).toBe(true);
    expect(canonical(modalBody(container))).toBe(canonical(GOLD_SELECT_DIALOG));
    fireEvent.submit(modalBody(container).querySelector("form") as HTMLFormElement);
    expect(toast(container).textContent).toBe("Demo: gold selected for preparation. Receipt remains unconfirmed.");
    expect(modal(container).open).toBe(false);
  });

  it("Edit / create gold booking opens New booking; Review incoming stock goes to Stock", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "gold-ledger");
    fireEvent.click(await screen.findByRole("button", { name: "Edit / create gold booking" }));
    expect(container.ownerDocument.querySelector("#modalTitle")?.textContent).toBe("New booking · SCR-07");
    fireEvent.click(within(modal(container)).getByRole("button", { name: "Close" }));
    fireEvent.click(screen.getByRole("button", { name: "Review incoming stock" }));
    expect(container.querySelector("#title")?.textContent).toBe("Stock");
  });

  it("an error shows the alert with Retry; a bad shape gives the result-shape alert", async () => {
    const { port } = mockPort(() => ({ status: 500, body: PROBLEM_500 }));
    renderDesk(screens, port, "gold-ledger");
    expect(screen.getByText("Loading ledger").getAttribute("role")).toBe("status");
    expect((await screen.findByRole("alert")).textContent).toContain("The ledger could not be loaded (INTERNAL).");
    cleanup();

    const bad = mockPort((key, req) =>
      key === "status"
        ? { status: 200, body: { items: [{ kind: "ledger_booking", commodity_code: "gold" }], next_cursor: null } }
        : onePage(key, req),
    );
    renderDesk(screens, bad.port, "gold-ledger");
    expect((await screen.findByRole("alert")).textContent).toContain("The ledger answer was not in the expected shape.");
  });
});

describe("Silver Ledger (CR-221)", () => {
  it("renders the prototype's Silver Ledger markup from the status read", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "silver-ledger");
    await screen.findByText("Delivery selection · SCR-08");
    expect(canonical(content(container))).toBe(canonical(SILVER_LEDGER));
    expect(container.querySelectorAll("#content .panel")).toHaveLength(3);
  });

  it("Select delivery toggles the inline selection form; its save toasts", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "silver-ledger");
    const form = (await screen.findByText("Delivery selection · SCR-08")).closest("form") as HTMLFormElement;
    expect(form.id).toBe("selectDelivery");
    expect(form.classList.contains("hidden")).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "Select delivery" }));
    expect(form.classList.contains("hidden")).toBe(false);
    fireEvent.submit(form);
    expect(toast(container).textContent).toBe("Demo selection saved; confirmed delivered quantity remains unchanged.");
    fireEvent.click(screen.getByRole("button", { name: "Select delivery" }));
    expect(form.classList.contains("hidden")).toBe(true);
  });

  it("Weight history opens SCR-15; Preview application toasts; Edit booking opens New booking", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "silver-ledger");
    fireEvent.click(await screen.findByRole("button", { name: "Weight history & apply carried weight" }));
    expect(canonical(modalBody(container))).toBe(canonical(WEIGHT_HISTORY_DIALOG));
    fireEvent.click(within(modal(container)).getByRole("button", { name: "Preview application" }));
    expect(toast(container).textContent).toBe(
      "Demo preview only. Business eligibility policy must be agreed before live application.",
    );
    fireEvent.click(within(modal(container)).getByRole("button", { name: "Close" }));
    fireEvent.click(screen.getByRole("button", { name: "Edit booking" }));
    expect(container.ownerDocument.querySelector("#modalTitle")?.textContent).toBe("New booking · SCR-07");
  });

  it("Search company and Direction filter the party panels; Delivery details goes to Deliveries", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "silver-ledger");
    const panel = (await screen.findByText("Delivery selection · SCR-08")).closest("article") as HTMLElement;
    const search = screen.getByPlaceholderText("Legal company or nickname");
    fireEvent.change(search, { target: { value: "nobody" } });
    expect(panel.hidden).toBe(true);
    fireEvent.change(search, { target: { value: "SHREE METALS PVT" } });
    expect(panel.hidden).toBe(false);
    fireEvent.change(search, { target: { value: "" } });
    const direction = screen.getByLabelText("Direction") as HTMLSelectElement;
    fireEvent.change(direction, { target: { value: "PURCHASE" } });
    expect(panel.hidden).toBe(true);
    fireEvent.change(direction, { target: { value: "SALE" } });
    expect(panel.hidden).toBe(false);
    fireEvent.click(screen.getByRole("button", { name: "Delivery details" }));
    expect(container.querySelector("#title")?.textContent).toBe("Deliveries");
  });

  it("parseLedger is pure, skips other kinds and reports bad shapes", () => {
    const r = parseLedger(STATUS_ITEMS);
    expect(r.ok && r.value.bookings.length).toBe(3);
    expect(r.ok && r.value.accounts.length).toBe(2);
    const bad = parseLedger([{ kind: "weight_account", commodity_code: "silver", account_side: "OTHER" }]);
    expect(bad.ok).toBe(false);
    expect(parseLedger([{ kind: "position" }])).toEqual({ ok: true, value: { bookings: [], accounts: [] } });
  });
});

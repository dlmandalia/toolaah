import { cleanup, fireEvent, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import {
  parseStock,
  parseStockBars,
  parseSupplierReceipts,
  StockScreen,
  supplierBasis,
  supplierPreview,
} from "../../src/screens/stock";
import { PENDING_ITEMS, STATUS_ITEMS } from "../desk/fixtures";
import { canonical, content, mockPort, onePage, PROBLEM_500, renderDesk } from "../desk/harness";
import { STOCK, SUPPLIER_DIALOG } from "../desk/prototype";

afterEach(cleanup);

const screens = { stock: StockScreen };
const modal = (c: HTMLElement) => c.ownerDocument.querySelector("dialog#modal") as HTMLDialogElement;
const modalBody = (c: HTMLElement) => c.ownerDocument.querySelector("#modalBody") as HTMLElement;
const toast = (c: HTMLElement) => c.ownerDocument.querySelector("#toast") as HTMLElement;
const byId = <T extends HTMLElement>(c: HTMLElement, id: string) => c.ownerDocument.getElementById(id) as T;

describe("Stock (CR-222)", () => {
  it("renders the prototype's Stock markup from the status and pending reads", async () => {
    const { port, calls } = mockPort();
    const { container } = renderDesk(screens, port, "stock");
    await screen.findByText("Available stock · SCR-11");
    expect(canonical(content(container))).toBe(canonical(STOCK));
    const rows = [...content(container).querySelectorAll(".row")].map((r) => r.textContent);
    expect(rows).toEqual([
      "000471 · Silver31.000kg · 999 purity · Secure LogisticsReserve for DL-2041",
      "000472 · Silver29.800kg · Supplier DO received onlyNot available",
    ]);
    expect(new Set(calls.map((c) => c.key))).toEqual(new Set(["status", "pending", "events"]));
  });

  it("Review pasted rows shows the prototype's toast", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "stock");
    fireEvent.click(await screen.findByRole("button", { name: "Review pasted rows" }));
    expect(toast(container).textContent).toBe(
      "Demo review: confirm supplier, purchase links, duplicate identifiers and availability before committing.",
    );
  });

  it("Supplier receipt opens SCR-13 with the live preview of supplierMode()/supplierPreview()", async () => {
    const { port } = mockPort();
    const { container } = renderDesk(screens, port, "stock");
    fireEvent.click(await screen.findByRole("button", { name: "Supplier receipt" }));
    expect(modal(container).open).toBe(true);
    expect(canonical(modalBody(container))).toBe(canonical(SUPPLIER_DIALOG));
    const mode = byId<HTMLSelectElement>(container, "supplierMode");
    const qty = byId<HTMLInputElement>(container, "supplierQty");
    const rate = byId<HTMLInputElement>(container, "supplierRate");
    const projection = () => byId(container, "supplierProjection").textContent;
    expect(qty.disabled).toBe(true);
    fireEvent.change(mode, { target: { value: "all" } });
    expect(qty.value).toBe("1");
    expect(projection()).toBe("Price 1.000kg = ₹94,600; carry 0.000kg that supplier owes us. Draft only.");
    fireEvent.change(mode, { target: { value: "part" } });
    expect(qty.value).toBe("0.4");
    expect(qty.disabled).toBe(false);
    expect(projection()).toBe("Price 0.400kg = ₹37,840; carry 0.600kg that supplier owes us. Draft only.");
    fireEvent.change(qty, { target: { value: "0.333" } });
    fireEvent.change(rate, { target: { value: "94600.55" } });
    // 0.333 x 94600.55 = 31501.98315, shown to three places as toLocaleString("en-IN").
    expect(projection()).toBe("Price 0.333kg = ₹31,501.983; carry 0.667kg that supplier owes us. Draft only.");
    fireEvent.change(qty, { target: { value: "1.5" } });
    expect(projection()).toBe("Enter 0–1kg priced and a positive adjustment rate when pricing.");
    fireEvent.change(qty, { target: { value: "0.5" } });
    fireEvent.change(rate, { target: { value: "0" } });
    expect(projection()).toBe("Enter 0–1kg priced and a positive adjustment rate when pricing.");
    fireEvent.change(mode, { target: { value: "carry" } });
    expect(qty.value).toBe("0");
    expect(projection()).toBe("Price 0.000kg = ₹0; carry 1.000kg that supplier owes us. Draft only.");
    fireEvent.click(within(modal(container)).getByRole("button", { name: "Review supplier settlement" }));
    expect(modal(container).open).toBe(true);
    fireEvent.click(within(modal(container)).getByRole("button", { name: "Close" }));
    expect(modal(container).open).toBe(false);
  });

  it("supplierPreview is exact where floats are not", () => {
    const parsed = parseSupplierReceipts(PENDING_ITEMS);
    if (!parsed.ok) throw new Error("fixture");
    const basis = supplierBasis(parsed.value[0]);
    // 0.1 x 3 in floats is 0.30000000000000004; exact decimals give 0.3.
    expect(supplierPreview("0.1", "3", basis)).toBe("Price 0.100kg = ₹0.3; carry 0.900kg that supplier owes us. Draft only.");
    expect(supplierPreview("abc", "3", basis)).toBe("Enter 0–1kg priced and a positive adjustment rate when pricing.");
    expect(supplierPreview("-0.1", "3", basis)).toBe("Enter 0–1kg priced and a positive adjustment rate when pricing.");
  });

  it("parsers accept the fixture and reject bad shapes without throwing", () => {
    const ok = parseStock(STATUS_ITEMS, PENDING_ITEMS);
    expect(ok.ok && ok.value.bars.map((b) => b.bar_ref)).toEqual(["000471", "000472"]);
    expect(ok.ok && ok.value.receipts.map((r) => r.booking_ref)).toEqual(["BK-P-310"]);
    expect(parseStock([], []).ok).toBe(true);
    const bar = STATUS_ITEMS.find((i) => i.kind === "stock_bar") as Record<string, unknown>;
    const receipt = PENDING_ITEMS.find((i) => i.kind === "supplier_receipt") as Record<string, unknown>;
    const cases: [string, unknown[], (items: unknown[]) => { ok: boolean }][] = [
      ["a bar without available", [{ ...bar, available: undefined }], parseStockBars],
      ["an available bar without purity", [{ ...bar, purity: "" }], parseStockBars],
      ["an unavailable bar without a badge", [{ ...bar, available: false, detail: "x" }], parseStockBars],
      ["a non-decimal weight", [{ ...bar, actual_weight: "31kg" }], parseStockBars],
      ["an unknown metal", [{ ...bar, commodity_code: "platinum" }], parseStockBars],
      ["a receipt with a bad side", [{ ...receipt, account_side: "DEALER" }], parseSupplierReceipts],
      ["a receipt without a booking", [{ ...receipt, booking_ref: 7 }], parseSupplierReceipts],
      ["a non-object item", ["x"], parseStockBars],
    ];
    for (const [name, items, parse] of cases) expect(parse(items).ok, name).toBe(false);
  });

  it("a read error or a bad shape shows the alert with Retry", async () => {
    const { port } = mockPort(() => ({ status: 500, body: PROBLEM_500 }));
    renderDesk(screens, port, "stock");
    expect((await screen.findByRole("alert")).textContent).toContain("The stock could not be loaded (INTERNAL).");
    cleanup();
    const bad = mockPort((key, req) =>
      key === "status"
        ? { status: 200, body: { items: [{ kind: "stock_bar", bar_ref: "1" }], next_cursor: null } }
        : onePage(key, req),
    );
    renderDesk(screens, bad.port, "stock");
    expect((await screen.findByRole("alert")).textContent).toContain("not in the expected shape");
  });

  it("while loading it shows role=status", () => {
    const { port } = mockPort(() => new Promise(() => {}));
    renderDesk(screens, port, "stock");
    expect(screen.getByText("Loading stock").getAttribute("role")).toBe("status");
  });
});

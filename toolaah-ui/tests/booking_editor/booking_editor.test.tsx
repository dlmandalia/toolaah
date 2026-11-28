import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Problem, Trade, TradeCreate, TradePatch } from "../../src/api/gen";
import createRequest from "../../../contracts/fixtures/endpoints/createTrade/request.json";
import createResponse from "../../../contracts/fixtures/endpoints/createTrade/response.json";
import patchResponse from "../../../contracts/fixtures/endpoints/patchTrade/response.json";
import {
  BookingEditor,
  type BookingEditorProps,
  type Commodity,
  type Party,
  type SaveRequest,
  type SaveResult,
} from "../../src/screens/booking_editor";

afterEach(cleanup);

// Property lists of the contract schemas (contracts/openapi/core-v1.yaml).
const TRADE_CREATE_KEYS: Array<keyof TradeCreate> = [
  "side",
  "pricing_type",
  "trade_type",
  "counterparty_id",
  "commodity_id",
  "qty",
  "premium_paise",
  "mcx_paise",
  "gst_incl_price_paise",
  "duty_inr_per_unit_paise",
  "spot_usd_oz_e4",
  "spot_prem_usd_oz_e4",
  "fx_usd_inr_e4",
  "promised_date",
];
const TRADE_CREATE_REQUIRED: Array<keyof TradeCreate> = [
  "side",
  "pricing_type",
  "trade_type",
  "counterparty_id",
  "commodity_id",
  "qty",
];
const TRADE_PATCH_KEYS: Array<keyof TradePatch> = [...TRADE_CREATE_KEYS];
const EXTRAS_KEYS = ["gstCompanyId", "bookingDate", "note"];
const I64 = /^-?[0-9]{1,19}$/;

const PARTIES: Party[] = [
  { id: 7, display_name: "Shree Metals", gstCompanies: [{ id: 71, name: "Shree Metals Pvt Ltd" }] },
  {
    id: 8,
    display_name: "Western Refiners",
    gstCompanies: [
      { id: 81, name: "Western Refiners Ltd" },
      { id: 82, name: "Western Refiners Trading LLP" },
    ],
  },
  {
    id: 10,
    display_name: "Kanak Bullion",
    gstCompanies: [
      { id: 101, name: "Kanak Bullion Pvt Ltd" },
      { id: 102, name: "Kanak Gold LLP" },
    ],
  },
];

const COMMODITIES: Commodity[] = [
  {
    id: 1,
    name: "Silver",
    base_unit: "kg",
    priceBasis: "₹/kg",
    packageName: "Silver peti",
    packageQty: "300000",
  },
  { id: 2, name: "Gold", base_unit: "g", priceBasis: "₹/10g", packageName: "Gold 100g bar", packageQty: null },
];

const BASE_TRADE = { ...(patchResponse as Trade), version: 2 };

function deferred<T>() {
  let resolve!: (v: T) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

function setup(overrides: Partial<BookingEditorProps> = {}) {
  const save = vi.fn<(req: SaveRequest) => Promise<SaveResult>>();
  const props: BookingEditorProps = {
    mode: { kind: "create" },
    parties: PARTIES,
    commodities: COMMODITIES,
    businessDate: "2026-11-07",
    save,
    ...overrides,
  };
  render(<BookingEditor {...props} />);
  return { save: (overrides.save as typeof save | undefined) ?? save };
}

function field(label: RegExp | string) {
  const re = typeof label === "string" ? new RegExp(`^${label.replace(/[()/]/g, "\\$&")}`) : label;
  return screen.getByLabelText(re) as HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement;
}

function change(label: RegExp | string, value: string) {
  fireEvent.change(field(label), { target: { value } });
}

function labelOf(label: RegExp | string) {
  return field(label).closest("label") as HTMLElement;
}

async function submit() {
  await act(async () => {
    fireEvent.submit(screen.getByRole("button", { name: /save booking/i }).closest("form") as HTMLFormElement);
  });
}

function fillCreate(opts: { party?: string; qty?: string; premium?: string; rate?: string } = {}) {
  change("Nickname", opts.party ?? "7");
  change("Direction", "buy");
  change("Metal", "1");
  change("Nominal quantity", opts.qty ?? "30");
  if (opts.premium !== undefined) change("Premium / discount", opts.premium);
  if (opts.rate !== undefined) change("Confirmed Reference Rate", opts.rate);
}

function okWith(trade: Trade): SaveResult {
  return { ok: true, trade };
}

function problem(code: Problem["code"], extra: Partial<Problem> = {}): Problem {
  return {
    type: `urn:toolaah:err:${code}`,
    title: `${code} title`,
    status: 409,
    code,
    code_num: 2000,
    trace_id: "t-1",
    ...extra,
  };
}

const STALE_MSG = "This booking was changed elsewhere. Reload to see the latest version.";

describe("AT-FR-30-a", () => {
  it("every field is editable whatever the pricing type or re-allot state", () => {
    const states: Array<Partial<Trade>> = [
      { pricing_type: "FIXED_MCX", reallot_state: "DONE" },
      { pricing_type: "FIXED_MCX", reallot_state: "PENDING" },
      { pricing_type: "UNFIXED_MCX_LATER", reallot_state: "PENDING", mcx_paise: undefined },
      { pricing_type: "OUTRIGHT", reallot_state: "DONE", gst_incl_price_paise: "15500000" },
    ];
    for (const s of states) {
      setup({ mode: { kind: "edit", trade: { ...BASE_TRADE, ...s } } });
      const form = screen.getByRole("button", { name: /save booking/i }).closest("form") as HTMLFormElement;
      const controls = form.querySelectorAll("input, select, textarea");
      expect(controls.length).toBe(11);
      controls.forEach((c) => {
        const el = c as HTMLInputElement;
        expect(el.disabled).toBe(false);
        expect(el.readOnly ?? false).toBe(false);
        expect(el.hidden).toBe(false);
        expect(el.type).not.toBe("hidden");
      });
      cleanup();
    }
  });

  it("a rate edit sends only mcx_paise with If-Match, then follows the new version", async () => {
    const save = vi.fn<(req: SaveRequest) => Promise<SaveResult>>();
    setup({ mode: { kind: "edit", trade: BASE_TRADE }, save });
    expect(screen.getByRole("heading", { name: "Edit booking · SCR-07" })).toBeTruthy();
    expect(screen.getByText(/version 2/i)).toBeTruthy();
    expect(field("Confirmed Reference Rate").value).toBe("150169");

    save.mockResolvedValueOnce(okWith({ ...BASE_TRADE, mcx_paise: "15020050", version: 3 }));
    change("Confirmed Reference Rate", "150200.50");
    await submit();
    expect(save).toHaveBeenCalledTimes(1);
    const req = save.mock.calls[0][0];
    expect(req.kind).toBe("patch");
    if (req.kind !== "patch") throw new Error("expected patch");
    expect(req.id).toBe(101);
    expect(req.ifMatch).toBe(2);
    expect(req.body).toEqual({ mcx_paise: "15020050" });
    expect(screen.getByText(/version 3/i)).toBeTruthy();

    save.mockResolvedValueOnce(okWith({ ...BASE_TRADE, mcx_paise: "15020050", premium_paise: "60000", version: 4 }));
    change("Premium / discount", "600");
    await submit();
    expect(save).toHaveBeenCalledTimes(2);
    const req2 = save.mock.calls[1][0];
    if (req2.kind !== "patch") throw new Error("expected patch");
    expect(req2.ifMatch).toBe(3);
    expect(req2.body).toEqual({ premium_paise: "60000" });
  });
});

describe("AT-FR-105-a", () => {
  it("two GST companies and no pick: required message, zero calls; a pick is sent", async () => {
    const { save } = setup();
    save.mockResolvedValue(okWith(createResponse as Trade));
    fillCreate({ party: "8" });
    const legal = field("Legal company") as HTMLSelectElement;
    expect(Array.from(legal.options).filter((o) => o.value !== "").map((o) => o.text)).toEqual([
      "Western Refiners Ltd",
      "Western Refiners Trading LLP",
    ]);
    expect(legal.value).toBe("");
    await submit();
    expect(within(labelOf("Legal company")).getByText("Choose the legal company for this booking.")).toBeTruthy();
    expect(save).toHaveBeenCalledTimes(0);

    change("Legal company", "82");
    await submit();
    expect(save).toHaveBeenCalledTimes(1);
    expect(save.mock.calls[0][0].extras.gstCompanyId).toBe(82);
  });

  it("one GST company is preselected and sent", async () => {
    const { save } = setup();
    save.mockResolvedValue(okWith(createResponse as Trade));
    fillCreate({ party: "7" });
    expect(field("Legal company").value).toBe("71");
    expect((field("Legal company") as HTMLSelectElement).selectedOptions[0].text).toBe("Shree Metals Pvt Ltd");
    await submit();
    expect(save).toHaveBeenCalledTimes(1);
    expect(save.mock.calls[0][0].extras.gstCompanyId).toBe(71);
  });

  it("switching to a party that does not own the pick clears it", () => {
    setup();
    change("Nickname", "8");
    change("Legal company", "82");
    expect(field("Legal company").value).toBe("82");
    change("Nickname", "10");
    expect(field("Legal company").value).toBe("");
    const opts = Array.from((field("Legal company") as HTMLSelectElement).options).map((o) => o.value);
    expect(opts).not.toContain("82");
  });
});

describe("booking_editor_implements_port_against_mock", () => {
  it("renders the prototype fields in order with the notice and one primary button", () => {
    setup();
    fillCreate({ qty: "120", premium: "600" });
    expect(screen.getByRole("heading", { name: "New booking · SCR-07" })).toBeTruthy();
    const form = screen.getByRole("button", { name: /save booking/i }).closest("form") as HTMLFormElement;
    const labels = Array.from(form.querySelectorAll(".formgrid > label")).map(
      (l) => (l.firstChild as Text).textContent,
    );
    expect(labels).toEqual([
      "Nickname",
      "Legal company",
      "Direction",
      "Metal",
      "Nominal quantity (kg)",
      "Product",
      "Pricing method",
      "Premium / discount (₹ per basis)",
      "Confirmed Reference Rate (optional)",
      "Booking date",
      "Reference or note",
    ]);
    expect(form.querySelector("label.wide textarea")).toBeTruthy();
    expect(form.querySelector("p.notice")?.textContent).toMatch(/^120kg silver = 4 nominal petis\./);
    expect(form.querySelectorAll("button.primary[type=submit]").length).toBe(1);
    expect((field("Metal") as HTMLSelectElement).selectedOptions[0].text).toBe("Silver · ₹/kg");
    expect((field("Product") as HTMLSelectElement).selectedOptions[0].text).toBe("Silver peti · 30kg nominal");
    expect(field("Booking date").value).toBe("2026-11-07");
    change("Product", "2");
    const metal = field("Metal") as HTMLSelectElement;
    expect(metal.value).toBe("2");
    expect(metal.options[metal.selectedIndex].text).toBe("Gold · ₹/10g");
  });

  it("a create matches the createTrade fixture body exactly", async () => {
    const { save } = setup();
    save.mockResolvedValue(okWith(createResponse as Trade));
    fillCreate({ qty: "30", premium: "500", rate: "150169" });
    change("Reference or note", "phone deal");
    await submit();
    expect(save).toHaveBeenCalledTimes(1);
    const req = save.mock.calls[0][0];
    if (req.kind !== "create") throw new Error("expected create");
    const { promised_date: _omit, ...expected } = createRequest;
    expect(req.body).toEqual(expected);
    for (const k of Object.keys(req.body)) expect(TRADE_CREATE_KEYS).toContain(k);
    for (const k of TRADE_CREATE_REQUIRED) expect(req.body).toHaveProperty(k);
    for (const k of EXTRAS_KEYS) expect(req.body).not.toHaveProperty(k);
    expect(req.extras).toEqual({ gstCompanyId: 71, bookingDate: "2026-11-07", note: "phone deal" });
    // The form now holds the returned trade.
    expect(screen.getByRole("heading", { name: "Edit booking · SCR-07" })).toBeTruthy();
    expect(screen.getByText(/version 2/i)).toBeTruthy();
  });

  it("120 kg silver and decimal inputs convert exactly", async () => {
    const { save } = setup();
    save.mockResolvedValue(okWith(createResponse as Trade));
    fillCreate({ qty: "120", premium: "0.1", rate: "940.01" });
    await submit();
    const req = save.mock.calls[0][0];
    if (req.kind !== "create") throw new Error("expected create");
    expect(req.body.qty).toEqual({ value: "1200000", unit_code: "kg" });
    expect(req.body.premium_paise).toBe("10");
    expect(req.body.mcx_paise).toBe("94001");
    expect(req.body.trade_type).toBe("standard");
    for (const v of [req.body.qty.value, req.body.premium_paise, req.body.mcx_paise]) expect(v).toMatch(I64);
  });

  it.each([
    ["0.2", "0.3", "-500", "2000", "30", "-50000"],
    ["0.0001", "0.1", "0.2", "1", "10", "20"],
  ])("qty %s rate %s premium %s is exact", async (qty, rate, premium, qtyE4, ratePaise, premPaise) => {
    const { save } = setup();
    save.mockResolvedValue(okWith(createResponse as Trade));
    fillCreate({ qty, premium, rate });
    await submit();
    const req = save.mock.calls[0][0];
    if (req.kind !== "create") throw new Error("expected create");
    expect(req.body.qty.value).toBe(qtyE4);
    expect(req.body.mcx_paise).toBe(ratePaise);
    expect(req.body.premium_paise).toBe(premPaise);
  });

  it("maps the pricing method for all three cases", async () => {
    const cases: Array<[string, string, Partial<TradeCreate>, string[]]> = [
      ["reference", "", { pricing_type: "UNFIXED_MCX_LATER" }, ["mcx_paise", "gst_incl_price_paise"]],
      ["reference", "94000", { pricing_type: "FIXED_MCX", mcx_paise: "9400000" }, ["gst_incl_price_paise"]],
      ["outright", "96820", { pricing_type: "OUTRIGHT", gst_incl_price_paise: "9682000" }, ["mcx_paise"]],
    ];
    for (const [method, rate, want, absent] of cases) {
      const { save } = setup();
      save.mockResolvedValue(okWith(createResponse as Trade));
      fillCreate();
      change("Pricing method", method);
      if (rate) change("Confirmed Reference Rate", rate);
      await submit();
      const req = save.mock.calls[0][0];
      if (req.kind !== "create") throw new Error("expected create");
      expect(req.body).toMatchObject(want);
      for (const k of absent) expect(req.body).not.toHaveProperty(k);
      cleanup();
    }
  });

  it("edit bodies use only TradePatch keys and never carry extras", async () => {
    const save = vi.fn<(req: SaveRequest) => Promise<SaveResult>>();
    save.mockResolvedValue(okWith({ ...BASE_TRADE, version: 3 }));
    setup({ mode: { kind: "edit", trade: BASE_TRADE }, save });
    change("Nickname", "8");
    change("Legal company", "81");
    change("Direction", "sell");
    change("Metal", "2");
    change("Nominal quantity", "100");
    change("Pricing method", "outright");
    change("Premium / discount", "-500");
    change("Confirmed Reference Rate", "142500");
    change("Booking date", "2026-11-08");
    change("Reference or note", "rebooked");
    await submit();
    expect(save).toHaveBeenCalledTimes(1);
    const req = save.mock.calls[0][0];
    if (req.kind !== "patch") throw new Error("expected patch");
    for (const k of Object.keys(req.body)) expect(TRADE_PATCH_KEYS).toContain(k);
    for (const k of EXTRAS_KEYS) expect(req.body).not.toHaveProperty(k);
    expect(req.body).toEqual({
      side: "sell",
      pricing_type: "OUTRIGHT",
      counterparty_id: 8,
      commodity_id: 2,
      qty: { value: "1000000", unit_code: "g" },
      premium_paise: "-50000",
      gst_incl_price_paise: "14250000",
    });
    expect(req.extras).toEqual({ gstCompanyId: 81, bookingDate: "2026-11-08", note: "rebooked" });
  });
});

describe("booking_editor_errors_typed_zero_writes", () => {
  const clientCases: Array<[string, () => void, string, string]> = [
    ["missing nickname", () => (change("Nickname", ""), undefined), "Nickname", "Choose a nickname."],
    ["missing direction", () => change("Direction", ""), "Direction", "Choose a direction."],
    ["missing metal", () => change("Metal", ""), "Metal", "Choose a metal."],
    ["missing quantity", () => change("Nominal quantity", ""), "Nominal quantity", "Enter the nominal quantity."],
    ["missing booking date", () => change("Booking date", ""), "Booking date", "Enter the booking date."],
    ["qty 0", () => change("Nominal quantity", "0"), "Nominal quantity", "Quantity must be greater than 0."],
    [
      "qty with 5 decimals",
      () => change("Nominal quantity", "1.23456"),
      "Nominal quantity",
      "Use at most 4 decimal places.",
    ],
    [
      "premium with 3 decimals",
      () => change("Premium / discount", "1.234"),
      "Premium / discount",
      "Use at most 2 decimal places.",
    ],
    [
      "rate with 3 decimals",
      () => change("Confirmed Reference Rate", "94000.123"),
      "Confirmed Reference Rate",
      "Use at most 2 decimal places.",
    ],
    [
      "negative rate",
      () => change("Confirmed Reference Rate", "-1"),
      "Confirmed Reference Rate",
      "The rate cannot be negative.",
    ],
    [
      "outright without a rate",
      () => change("Pricing method", "outright"),
      "Confirmed Reference Rate",
      "Enter the GST-inclusive rate for an outright booking.",
    ],
  ];

  it.each(clientCases)("client check: %s shows its message and makes no call", async (_n, act_, label, msg) => {
    const { save } = setup();
    fillCreate({ premium: "600" });
    act_();
    const typed = field("Premium / discount").value;
    await submit();
    expect(within(labelOf(label)).getByText(msg)).toBeTruthy();
    expect(save).toHaveBeenCalledTimes(0);
    expect(field("Premium / discount").value).toBe(typed);
    expect(screen.queryByText("Booking saved.")).toBeNull();
  });

  it("clearing a stored amount is refused on screen with no call", async () => {
    const save = vi.fn<(req: SaveRequest) => Promise<SaveResult>>();
    setup({ mode: { kind: "edit", trade: BASE_TRADE }, save });
    change("Premium / discount", "");
    await submit();
    expect(within(labelOf("Premium / discount")).getByText("A saved amount cannot be cleared here.")).toBeTruthy();
    expect(save).toHaveBeenCalledTimes(0);
  });

  const serverCases: Array<[string, () => Promise<SaveResult>, string, string]> = [
    [
      "VALIDATION with fields",
      async () => ({
        ok: false,
        problem: problem("VALIDATION", { status: 422, fields: [{ path: "/mcx_paise", rule: "too_high" }] }),
      }),
      "Confirmed Reference Rate",
      "Rejected by the server (too_high).",
    ],
    ["VERSION_STALE", async () => ({ ok: false, problem: problem("VERSION_STALE") }), "", STALE_MSG],
    [
      "RELEASED_LOCKED",
      async () => ({ ok: false, problem: problem("RELEASED_LOCKED") }),
      "",
      "Released delivery rows lock this change: the quantity cannot go below what was delivered and the party cannot change.",
    ],
    [
      "unknown code",
      async () => ({ ok: false, problem: { ...problem("INTERNAL"), code: "NEW_CODE" as Problem["code"], title: "NEW_CODE title" } }),
      "",
      "NEW_CODE title",
    ],
    [
      "rejected promise",
      () => Promise.reject(new Error("socket hang up")),
      "",
      "The save did not complete. Your changes are kept; try again.",
    ],
  ];

  it.each(serverCases)("server error: %s keeps edits and version", async (_n, result, label, msg) => {
    const save = vi.fn<(req: SaveRequest) => Promise<SaveResult>>();
    save.mockImplementationOnce(result);
    setup({ mode: { kind: "edit", trade: BASE_TRADE }, save });
    change("Confirmed Reference Rate", "999999");
    await submit();
    expect(save).toHaveBeenCalledTimes(1);
    if (label) {
      expect(within(labelOf(label)).getByText(msg)).toBeTruthy();
    } else {
      expect(screen.getByRole("alert").textContent).toBe(msg);
    }
    expect(field("Confirmed Reference Rate").value).toBe("999999");
    expect(screen.queryByText("Booking saved.")).toBeNull();
    expect(screen.getByText(/version 2/i)).toBeTruthy();

    save.mockResolvedValueOnce(okWith({ ...BASE_TRADE, mcx_paise: "99999900", version: 3 }));
    await submit();
    const req = save.mock.calls[1][0];
    if (req.kind !== "patch") throw new Error("expected patch");
    expect(req.ifMatch).toBe(2);
    expect(screen.getByText("Booking saved.")).toBeTruthy();
  });

  it("a double submit while pending makes one call", async () => {
    const d = deferred<SaveResult>();
    const save = vi.fn<(req: SaveRequest) => Promise<SaveResult>>(() => d.promise);
    setup({ mode: { kind: "edit", trade: BASE_TRADE }, save });
    change("Confirmed Reference Rate", "150000");
    const button = screen.getByRole("button", { name: /save booking/i }) as HTMLButtonElement;
    await submit();
    expect(button.disabled).toBe(true);
    fireEvent.click(button);
    await submit();
    expect(save).toHaveBeenCalledTimes(1);
    await act(async () => {
      d.resolve(okWith({ ...BASE_TRADE, mcx_paise: "15000000", version: 3 }));
    });
    expect(button.disabled).toBe(false);
  });

  it("a save with no changes makes no call", async () => {
    const save = vi.fn<(req: SaveRequest) => Promise<SaveResult>>();
    setup({ mode: { kind: "edit", trade: BASE_TRADE }, save });
    change("Confirmed Reference Rate", "150169.00");
    await submit();
    expect(save).toHaveBeenCalledTimes(0);
    expect(screen.getByText("No changes to save.")).toBeTruthy();
  });
});

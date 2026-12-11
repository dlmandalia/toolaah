import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  ReceiptsScreen,
  buildBars,
  callCreateReceipt,
  normaliseBarNo,
  parseReceivedBars,
  toQtyValue,
  toTradeId,
  type CreateReceipt,
  type CreateReceiptArgs,
  type CreateReceiptResponse,
  type Problem,
  type ReceivedBar,
} from "../../src/screens/receipts";

interface Pending {
  resolve: (r: CreateReceiptResponse) => void;
  reject: (e: unknown) => void;
}

// Records every call; each call stays pending until the test settles it.
function mockCreate() {
  const calls: CreateReceiptArgs[] = [];
  const pending: Pending[] = [];
  const fn = vi.fn<CreateReceipt>(
    (args) =>
      new Promise<CreateReceiptResponse>((resolve, reject) => {
        calls.push(args);
        pending.push({ resolve, reject });
      }),
  );
  return { fn, calls, pending };
}

function problem(status: number, code: Problem["code"], detail?: string, fields?: Problem["fields"]): Problem {
  return {
    type: `urn:toolaah:err:${code}`,
    title: code,
    status,
    code,
    code_num: 1,
    trace_id: "t-1",
    ...(detail === undefined ? {} : { detail }),
    ...(fields === undefined ? {} : { fields }),
  };
}

const kg = (value: string) => ({ value, unit_code: "kg" });

function bar(bar_no: string, dup: ReceivedBar["dup"]): ReceivedBar {
  return { bar_no, weight: kg("304410"), supplier: "Western Refiners Ltd", brand: "MMTC", dup };
}

function barInputs() {
  return screen.getAllByLabelText("Bar no.") as HTMLInputElement[];
}

function weightInputs() {
  return screen.getAllByLabelText("Weight (kg)") as HTMLInputElement[];
}

function brandInputs() {
  return screen.getAllByLabelText("Brand") as HTMLInputElement[];
}

function declaredInputs() {
  return screen.getAllByLabelText("Declared weight (kg)") as HTMLInputElement[];
}

function tradeInput() {
  return screen.getByLabelText("Buy trade no.") as HTMLInputElement;
}

function fillTrade(value: string) {
  fireEvent.change(tradeInput(), { target: { value } });
}

function fillRow(i: number, barNo: string, weight: string, brand: string, declaredWeight: string) {
  fireEvent.change(barInputs()[i], { target: { value: barNo } });
  fireEvent.change(weightInputs()[i], { target: { value: weight } });
  fireEvent.change(brandInputs()[i], { target: { value: brand } });
  fireEvent.change(declaredInputs()[i], { target: { value: declaredWeight } });
}

// Sets a field to `value`, going through "x" first so an empty value still fires a change and marks it touched.
function touch(input: HTMLInputElement, value: string) {
  fireEvent.change(input, { target: { value: "x" } });
  fireEvent.change(input, { target: { value } });
}

function saveButton() {
  return screen.getByRole("button", { name: "Save" }) as HTMLButtonElement;
}

function receivedList() {
  return screen.getByRole("article", { name: "Received bars" });
}

async function settle(p: Pending, r: CreateReceiptResponse) {
  await act(async () => {
    p.resolve(r);
  });
}

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe("receipts screen", () => {
  it("AT-FR-51-a: a bar or box is saved with its bar no.; no bar no. is refused", async () => {
    const m = mockCreate();
    render(<ReceiptsScreen createReceipt={m.fn} unitCode="kg" receivedBars={[]} />);
    expect(screen.getByText("A box is entered as a bar.")).toBeTruthy();

    expect(tradeInput().value).toBe("");
    expect(brandInputs()[0].value).toBe("");
    expect(declaredInputs()[0].value).toBe("");
    fillTrade("42");
    fillRow(0, "B-77", "30.441", "MMTC", "30.44");
    fireEvent.click(saveButton());
    expect(m.fn).toHaveBeenCalledTimes(1);
    expect(m.calls[0].body).toEqual({
      trade_id: 42,
      bars: [
        {
          bar_no: "B-77",
          weight: { value: "304410", unit_code: "kg" },
          brand: "MMTC",
          declared_weight: { value: "304400", unit_code: "kg" },
        },
      ],
    });
    expect(typeof m.calls[0].body.trade_id).toBe("number");
    expect(m.calls[0].header["Idempotency-Key"]).toBeTruthy();
    expect(m.calls[0].header["X-Source"]).toBe("ui");
    await settle(m.pending[0], { status: 200, body: {} });
    expect(screen.getByText(/Receipt saved/).textContent).toContain("1 bar");
    expect(barInputs()).toHaveLength(1);
    expect(barInputs()[0].value).toBe("");
    expect(weightInputs()[0].value).toBe("");
    expect(brandInputs()[0].value).toBe("");
    expect(declaredInputs()[0].value).toBe("");
    expect(tradeInput().value).toBe("");

    m.fn.mockClear();
    fillTrade("42");
    fillRow(0, "B-78", "1", "MMTC", "1");
    fireEvent.click(screen.getByRole("button", { name: "Add bar" }));
    expect(brandInputs()[1].value).toBe("");
    fillRow(1, "   ", "2", "MMTC", "2");
    const req = screen.getByText("Bar no. required");
    expect(barInputs()[1].getAttribute("aria-invalid")).toBe("true");
    expect(barInputs()[1].getAttribute("aria-describedby")).toBe(req.id);
    expect(saveButton().disabled).toBe(true);
    fireEvent.click(saveButton());
    expect(m.fn).toHaveBeenCalledTimes(0);
  });

  it("AT-FR-102-a: a matching bar is flagged until marked same or distinct; zeros kept", async () => {
    const m = mockCreate();
    const flagged = [bar("004672", { state: "flagged", match_bar_no: "004671" })];
    const { rerender } = render(<ReceiptsScreen createReceipt={m.fn} unitCode="kg" receivedBars={flagged} />);
    let row = within(receivedList()).getByText("004672").closest(".row") as HTMLElement;
    expect(within(row).getByText("Possible same bar").className).toContain("amber");
    expect(within(row).getByText(/Matches bar 004671/)).toBeTruthy();
    expect(within(row).getByText(/30\.441 kg/)).toBeTruthy();
    expect(within(row).getByText(/Western Refiners Ltd/)).toBeTruthy();
    expect(within(row).getByText(/MMTC/)).toBeTruthy();

    rerender(<ReceiptsScreen createReceipt={m.fn} unitCode="kg" receivedBars={flagged} />);
    expect(within(receivedList()).getByText("Possible same bar")).toBeTruthy();

    rerender(
      <ReceiptsScreen
        createReceipt={m.fn}
        unitCode="kg"
        receivedBars={[bar("004672", { state: "marked_same", match_bar_no: "004671" })]}
      />,
    );
    row = within(receivedList()).getByText("004672").closest(".row") as HTMLElement;
    expect(within(row).getByText("Marked same as bar 004671")).toBeTruthy();
    expect(within(row).queryByText("Possible same bar")).toBeNull();

    rerender(
      <ReceiptsScreen
        createReceipt={m.fn}
        unitCode="kg"
        receivedBars={[bar("004672", { state: "marked_distinct", match_bar_no: "004671" })]}
      />,
    );
    row = within(receivedList()).getByText("004672").closest(".row") as HTMLElement;
    expect(within(row).getByText("Marked distinct from bar 004671")).toBeTruthy();
    expect(within(row).queryByText("Possible same bar")).toBeNull();
    expect(screen.queryByRole("button", { name: /same|distinct/i })).toBeNull();

    fillTrade("7");
    fillRow(0, "  004671 ", "1.5", "PAMP", "1.5");
    expect(barInputs()[0].type).toBe("text");
    expect(barInputs()[0].value).toBe("  004671 ");
    fireEvent.click(saveButton());
    expect(m.calls[0].body.bars[0].bar_no).toBe("004671");
    expect(m.calls[0].body.bars[0].weight).toEqual({ value: "15000", unit_code: "kg" });
    expect(within(receivedList()).getByText("004672")).toBeTruthy();
  });

  it("receipts_implements_port_against_mock: one call per save, keys, in-flight and 202", async () => {
    const m = mockCreate();
    render(<ReceiptsScreen createReceipt={m.fn} unitCode="kg" receivedBars={undefined} />);
    expect(within(receivedList()).getByText("No received bars yet.").className).toContain("empty");

    fillTrade("42");
    fillRow(0, "000481", "30.441", "MMTC", "30.44");
    fireEvent.click(screen.getByRole("button", { name: "Add bar" }));
    fillRow(1, "G00019", "0.1", "Valcambi", "0.1");
    fireEvent.click(saveButton());
    fireEvent.click(saveButton());
    expect(saveButton().disabled).toBe(true);
    expect(m.fn).toHaveBeenCalledTimes(1);
    expect(m.calls[0].body).toEqual({
      trade_id: 42,
      bars: [
        { bar_no: "000481", weight: kg("304410"), brand: "MMTC", declared_weight: kg("304400") },
        { bar_no: "G00019", weight: kg("1000"), brand: "Valcambi", declared_weight: kg("1000") },
      ],
    });

    await settle(m.pending[0], { status: 503, body: problem(503, "BUSY") });
    const key1 = m.calls[0].header["Idempotency-Key"];
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(m.fn).toHaveBeenCalledTimes(2);
    expect(m.calls[1].header["Idempotency-Key"]).toBe(key1);

    await settle(m.pending[1], { status: 503, body: problem(503, "BUSY") });
    fireEvent.change(weightInputs()[1], { target: { value: "0.2" } });
    fireEvent.click(saveButton());
    expect(m.fn).toHaveBeenCalledTimes(3);
    expect(m.calls[2].header["Idempotency-Key"]).not.toBe(key1);
    expect(m.calls[2].body.bars[1].weight).toEqual(kg("2000"));

    // An edit to only the Brand, or only the Declared weight, also means a new key.
    const key3 = m.calls[2].header["Idempotency-Key"];
    await settle(m.pending[2], { status: 503, body: problem(503, "BUSY") });
    fireEvent.change(brandInputs()[1], { target: { value: "Valcambi SA" } });
    fireEvent.click(saveButton());
    expect(m.fn).toHaveBeenCalledTimes(4);
    const key4 = m.calls[3].header["Idempotency-Key"];
    expect(key4).not.toBe(key3);
    expect(key4).not.toBe(key1);
    expect(m.calls[3].body.bars[1].brand).toBe("Valcambi SA");

    await settle(m.pending[3], { status: 503, body: problem(503, "BUSY") });
    fireEvent.change(declaredInputs()[1], { target: { value: "0.25" } });
    fireEvent.click(saveButton());
    expect(m.fn).toHaveBeenCalledTimes(5);
    const key5 = m.calls[4].header["Idempotency-Key"];
    expect([key1, key3, key4]).not.toContain(key5);
    expect(m.calls[4].body.bars[1].declared_weight).toEqual(kg("2500"));

    await settle(m.pending[4], { status: 503, body: problem(503, "BUSY") });
    fillTrade("43");
    fireEvent.click(saveButton());
    expect(m.fn).toHaveBeenCalledTimes(6);
    expect([key1, key3, key4, key5]).not.toContain(m.calls[5].header["Idempotency-Key"]);
    expect(m.calls[5].body.trade_id).toBe(43);

    vi.useFakeTimers();
    await settle(m.pending[5], { status: 202, body: { state: "IN_PROGRESS" } });
    expect(screen.getByText("In progress").className).toContain("notice");
    await act(async () => {
      vi.advanceTimersByTime(10_000);
    });
    expect(m.fn).toHaveBeenCalledTimes(6);
    expect(barInputs()[0].value).toBe("000481");
    expect(barInputs()[1].value).toBe("G00019");
    expect(brandInputs()[1].value).toBe("Valcambi SA");
    expect(declaredInputs()[1].value).toBe("0.25");
    expect(tradeInput().value).toBe("43");

    fireEvent.click(screen.getAllByRole("button", { name: "Remove" })[1]);
    expect(barInputs()).toHaveLength(1);
    expect((screen.getByRole("button", { name: "Remove" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("receipts_errors_typed_zero_writes: every failure is typed, shown with Retry, and writes nothing", async () => {
    const setItem = vi.spyOn(Storage.prototype, "setItem");
    const args: CreateReceiptArgs = {
      header: { "Idempotency-Key": "k", "X-Source": "ui" },
      body: { trade_id: 42, bars: [{ bar_no: "B-1", weight: kg("10000"), brand: "MMTC", declared_weight: kg("10000") }] },
    };
    const cases: { name: string; answer: () => Promise<CreateReceiptResponse>; kind: string; code?: string }[] = [
      {
        name: "404",
        answer: async () => ({ status: 404, body: problem(404, "NOT_FOUND") }),
        kind: "PROBLEM",
        code: "NOT_FOUND",
      },
      { name: "401", answer: async () => ({ status: 401, body: problem(401, "UNAUTHORIZED") }), kind: "PROBLEM", code: "UNAUTHORIZED" },
      {
        name: "409",
        answer: async () => ({
          status: 409,
          body: problem(409, "BAR_ALLOCATED", "Bar B-1 is allocated", [{ path: "/bars/0/bar_no", rule: "allocated" }]),
        }),
        kind: "PROBLEM",
        code: "BAR_ALLOCATED",
      },
      {
        name: "422",
        answer: async () => ({
          status: 422,
          body: problem(422, "WEIGHT_TOLERANCE", "Off by 0.2 kg", [{ path: "/bars/0/weight", rule: "tolerance" }]),
        }),
        kind: "PROBLEM",
        code: "WEIGHT_TOLERANCE",
      },
      { name: "500", answer: async () => ({ status: 500, body: problem(500, "INTERNAL") }), kind: "PROBLEM", code: "INTERNAL" },
      { name: "503", answer: async () => ({ status: 503, body: problem(503, "BUSY") }), kind: "PROBLEM", code: "BUSY" },
      { name: "504", answer: async () => ({ status: 504, body: problem(504, "DEADLINE") }), kind: "PROBLEM", code: "DEADLINE" },
      { name: "rejected", answer: () => Promise.reject(new TypeError("Failed to fetch")), kind: "NETWORK" },
      {
        name: "418",
        answer: async () => ({ status: 418, body: { teapot: true } }) as unknown as CreateReceiptResponse,
        kind: "UNEXPECTED_RESPONSE",
      },
    ];

    for (const c of cases) {
      const r = await callCreateReceipt(vi.fn<CreateReceipt>(c.answer), args);
      expect(r.ok, c.name).toBe(false);
      if (r.ok) continue;
      expect(r.error.kind, c.name).toBe(c.kind);
      if (c.code !== undefined && r.error.kind === "PROBLEM") {
        expect(r.error.code, c.name).toBe(c.code);
        expect(r.error.status, c.name).toBe(Number(c.name));
        expect(r.error.trace_id, c.name).toBe("t-1");
      }

      const fn = vi.fn<CreateReceipt>(c.answer);
      render(<ReceiptsScreen createReceipt={fn} unitCode="kg" receivedBars={[]} />);
      fillTrade("42");
      fillRow(0, "004671", "30.441", "MMTC", "30.44");
      await act(async () => {
        fireEvent.click(saveButton());
      });
      const alert = screen.getByRole("alert");
      expect(within(alert).getByRole("button", { name: "Retry" }), c.name).toBeTruthy();
      if (c.name === "422") {
        expect(within(alert).getByText("Weight outside tolerance")).toBeTruthy();
        expect(within(alert).getByText("Off by 0.2 kg")).toBeTruthy();
        expect(within(alert).getByText("/bars/0/weight: tolerance")).toBeTruthy();
      }
      if (c.name === "404") {
        expect(within(alert).getByText("Trade not found")).toBeTruthy();
      }
      if (c.name === "409") {
        expect(within(alert).getByText("Bar B-1 is allocated")).toBeTruthy();
        expect(within(alert).getByText("/bars/0/bar_no: allocated")).toBeTruthy();
      }
      expect(barInputs()[0].value, c.name).toBe("004671");
      expect(weightInputs()[0].value, c.name).toBe("30.441");
      expect(brandInputs()[0].value, c.name).toBe("MMTC");
      expect(declaredInputs()[0].value, c.name).toBe("30.44");
      expect(tradeInput().value, c.name).toBe("42");
      expect(screen.queryByText(/Receipt saved/), c.name).toBeNull();
      await act(async () => {
        await Promise.resolve();
      });
      expect(fn, c.name).toHaveBeenCalledTimes(1);
      cleanup();
    }
    expect(setItem).toHaveBeenCalledTimes(0);
  });

  it("receipts helpers: bar no. trim, exact weight value, received-bars parser", () => {
    expect(normaliseBarNo("  004671 ")).toBe("004671");
    expect(normaliseBarNo("a  b")).toBe("a  b");

    expect(toQtyValue("1")).toBe("10000");
    expect(toQtyValue("30.441")).toBe("304410");
    expect(toQtyValue("0.0001")).toBe("1");
    for (const bad of ["", "0", "-1", "abc", "1.23456", "0.0000", "1e3", "12345678901234567890"]) {
      expect(toQtyValue(bad), bad).toBeNull();
    }

    expect(parseReceivedBars(undefined)).toEqual({ ok: true, bars: [] });
    const good = [bar("004672", { state: "flagged", match_bar_no: "004671" }), bar("004673", { state: "none" })];
    expect(parseReceivedBars(good)).toEqual({ ok: true, bars: good });

    const bads: unknown[] = [
      null,
      {},
      [{ bar_no: 4671 }],
      [{ ...bar("004672", { state: "none" }), dup: { state: "flagged" } }],
      [{ ...bar("004672", { state: "none" }), weight: { value: 30.4, unit_code: "kg" } }],
    ];
    for (const b of bads) {
      const r = parseReceivedBars(b);
      expect(r.ok).toBe(false);
      if (!r.ok) expect(r.error.kind).toBe("RECEIVED_SHAPE");
    }

    const m = mockCreate();
    render(<ReceiptsScreen createReceipt={m.fn} unitCode="kg" receivedBars={[{ bar_no: 4671 }]} />);
    const list = receivedList();
    expect(within(list).getByRole("alert")).toBeTruthy();
    expect(list.querySelectorAll(".row")).toHaveLength(0);
  });
  it("receipts entry: brand sent as typed; bad trade, brand or declared weight blocks Save", () => {
    const m = mockCreate();
    render(<ReceiptsScreen createReceipt={m.fn} unitCode="kg" receivedBars={[]} />);
    fillTrade(" 0042 ");
    fillRow(0, "B-1", "1", " Valcambi ", "1.0001");
    fireEvent.click(saveButton());
    expect(m.fn).toHaveBeenCalledTimes(1);
    expect(m.calls[0].body).toEqual({
      trade_id: 42,
      bars: [{ bar_no: "B-1", weight: kg("10000"), brand: " Valcambi ", declared_weight: kg("10001") }],
    });
    cleanup();

    for (const bad of ["", "0", "-3", "1.5", "1e3", "4 2", "abc", "9007199254740992"]) {
      const t = mockCreate();
      render(<ReceiptsScreen createReceipt={t.fn} unitCode="kg" receivedBars={[]} />);
      fillRow(0, "B-1", "1", "MMTC", "1");
      touch(tradeInput(), bad);
      expect(saveButton().disabled, bad).toBe(true);
      fireEvent.click(saveButton());
      expect(t.fn, bad).toHaveBeenCalledTimes(0);
      const msg = screen.getByText("Enter a trade no. of 1 or more");
      expect(tradeInput().getAttribute("aria-invalid"), bad).toBe("true");
      expect(tradeInput().getAttribute("aria-describedby"), bad).toBe(msg.id);
      cleanup();
    }

    // An untouched empty trade blocks Save without showing its message.
    const u = mockCreate();
    render(<ReceiptsScreen createReceipt={u.fn} unitCode="kg" receivedBars={[]} />);
    fillRow(0, "B-1", "1", "MMTC", "1");
    expect(screen.queryByText("Enter a trade no. of 1 or more")).toBeNull();
    expect(tradeInput().getAttribute("aria-invalid")).toBeNull();
    expect(saveButton().disabled).toBe(true);
    fireEvent.click(saveButton());
    expect(u.fn).toHaveBeenCalledTimes(0);
    cleanup();

    for (const bad of ["", "   "]) {
      const b = mockCreate();
      render(<ReceiptsScreen createReceipt={b.fn} unitCode="kg" receivedBars={[]} />);
      fillTrade("42");
      fillRow(0, "B-1", "1", "MMTC", "1");
      fireEvent.click(screen.getByRole("button", { name: "Add bar" }));
      fillRow(1, "B-2", "1", "MMTC", "1");
      touch(brandInputs()[1], bad);
      expect(saveButton().disabled, JSON.stringify(bad)).toBe(true);
      fireEvent.click(saveButton());
      expect(b.fn, JSON.stringify(bad)).toHaveBeenCalledTimes(0);
      const msg = screen.getByText("Brand required");
      expect(brandInputs()[1].getAttribute("aria-invalid")).toBe("true");
      expect(brandInputs()[1].getAttribute("aria-describedby")).toBe(msg.id);
      expect(brandInputs()[0].getAttribute("aria-invalid")).toBeNull();
      cleanup();
    }

    for (const bad of ["", "0", "abc", "1.23456"]) {
      const d = mockCreate();
      render(<ReceiptsScreen createReceipt={d.fn} unitCode="kg" receivedBars={[]} />);
      fillTrade("42");
      fillRow(0, "B-1", "1", "MMTC", "1");
      touch(declaredInputs()[0], bad);
      expect(saveButton().disabled, bad).toBe(true);
      fireEvent.click(saveButton());
      expect(d.fn, bad).toHaveBeenCalledTimes(0);
      const msg = screen.getByText("Enter a declared weight above 0, up to 4 decimals");
      expect(declaredInputs()[0].getAttribute("aria-invalid"), bad).toBe("true");
      expect(declaredInputs()[0].getAttribute("aria-describedby"), bad).toBe(msg.id);
      cleanup();
    }
  });

  it("receipts entry: field order in a row is bar no., weight, brand, declared weight", () => {
    const m = mockCreate();
    render(<ReceiptsScreen createReceipt={m.fn} unitCode="kg" receivedBars={[]} />);
    const grid = barInputs()[0].closest(".formgrid") as HTMLElement;
    const inputs = Array.from(grid.querySelectorAll("input"));
    expect(inputs).toEqual([barInputs()[0], weightInputs()[0], brandInputs()[0], declaredInputs()[0]]);
    expect(tradeInput().closest(".formgrid")).not.toBe(grid);
    expect(tradeInput().closest(".formgrid")).toBeTruthy();
  });

  it("receipts server field paths: a VALIDATION on trade_id shows its path: rule line", async () => {
    const fn = vi.fn<CreateReceipt>(async () => ({
      status: 422,
      body: problem(422, "VALIDATION", undefined, [{ path: "trade_id", rule: "minimum" }]),
    }) as unknown as CreateReceiptResponse);
    render(<ReceiptsScreen createReceipt={fn} unitCode="kg" receivedBars={[]} />);
    fillTrade("42");
    fillRow(0, "B-1", "1", "MMTC", "1");
    await act(async () => {
      fireEvent.click(saveButton());
    });
    const alert = screen.getByRole("alert");
    expect(within(alert).getByText("trade_id: minimum")).toBeTruthy();
    expect(within(alert).getByRole("button", { name: "Retry" })).toBeTruthy();
  });

  it("receipts buildBars and toTradeId: trade rule and VALIDATION naming row and field", () => {
    expect(toTradeId("42")).toBe(42);
    expect(toTradeId(" 7 ")).toBe(7);
    expect(toTradeId("007")).toBe(7);
    expect(toTradeId("9007199254740991")).toBe(Number.MAX_SAFE_INTEGER);
    for (const bad of ["", "0", "-3", "+3", "1.5", "1e3", "4 2", "abc", "9007199254740992", "000"]) {
      expect(toTradeId(bad), bad).toBeNull();
    }

    expect(buildBars([{ barNo: "B-1", weight: "1", brand: "", declaredWeight: "x" }], "kg", "0")).toEqual({
      ok: false,
      error: {
        kind: "VALIDATION",
        rows: [0],
        fields: [
          { row: null, field: "trade_id" },
          { row: 0, field: "brand" },
          { row: 0, field: "declared_weight" },
        ],
      },
    });
    expect(
      buildBars(
        [
          { barNo: "B-1", weight: "1", brand: "MMTC", declaredWeight: "1" },
          { barNo: " ", weight: "0", brand: " ", declaredWeight: "" },
        ],
        "kg",
        "5",
      ),
    ).toEqual({
      ok: false,
      error: {
        kind: "VALIDATION",
        rows: [1],
        fields: [
          { row: 1, field: "bar_no" },
          { row: 1, field: "weight" },
          { row: 1, field: "brand" },
          { row: 1, field: "declared_weight" },
        ],
      },
    });
    expect(buildBars([{ barNo: " B-1 ", weight: "2.5", brand: " PAMP", declaredWeight: "2.4999" }], "g", " 9 ")).toEqual({
      ok: true,
      trade_id: 9,
      bars: [
        {
          bar_no: "B-1",
          weight: { value: "25000", unit_code: "g" },
          brand: " PAMP",
          declared_weight: { value: "24999", unit_code: "g" },
        },
      ],
    });
  });
});

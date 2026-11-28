import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  ReceiptsScreen,
  callCreateReceipt,
  normaliseBarNo,
  parseReceivedBars,
  toQtyValue,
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

function fillRow(i: number, barNo: string, weight: string) {
  fireEvent.change(barInputs()[i], { target: { value: barNo } });
  fireEvent.change(weightInputs()[i], { target: { value: weight } });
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

    fillRow(0, "B-77", "30.441");
    fireEvent.click(saveButton());
    expect(m.fn).toHaveBeenCalledTimes(1);
    expect(m.calls[0].body).toEqual({ bars: [{ bar_no: "B-77", weight: { value: "304410", unit_code: "kg" } }] });
    expect(m.calls[0].header["Idempotency-Key"]).toBeTruthy();
    expect(m.calls[0].header["X-Source"]).toBe("ui");
    await settle(m.pending[0], { status: 200, body: {} });
    expect(screen.getByText(/Receipt saved/).textContent).toContain("1 bar");
    expect(barInputs()).toHaveLength(1);
    expect(barInputs()[0].value).toBe("");

    m.fn.mockClear();
    fillRow(0, "B-78", "1");
    fireEvent.click(screen.getByRole("button", { name: "Add bar" }));
    fillRow(1, "   ", "2");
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

    fillRow(0, "  004671 ", "1.5");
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

    fillRow(0, "000481", "30.441");
    fireEvent.click(screen.getByRole("button", { name: "Add bar" }));
    fillRow(1, "G00019", "0.1");
    fireEvent.click(saveButton());
    fireEvent.click(saveButton());
    expect(saveButton().disabled).toBe(true);
    expect(m.fn).toHaveBeenCalledTimes(1);
    expect(m.calls[0].body).toEqual({
      bars: [
        { bar_no: "000481", weight: kg("304410") },
        { bar_no: "G00019", weight: kg("1000") },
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

    vi.useFakeTimers();
    await settle(m.pending[2], { status: 202, body: { state: "IN_PROGRESS" } });
    expect(screen.getByText("In progress").className).toContain("notice");
    await act(async () => {
      vi.advanceTimersByTime(10_000);
    });
    expect(m.fn).toHaveBeenCalledTimes(3);
    expect(barInputs()[0].value).toBe("000481");
    expect(barInputs()[1].value).toBe("G00019");

    fireEvent.click(screen.getAllByRole("button", { name: "Remove" })[1]);
    expect(barInputs()).toHaveLength(1);
    expect((screen.getByRole("button", { name: "Remove" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("receipts_errors_typed_zero_writes: every failure is typed, shown with Retry, and writes nothing", async () => {
    const setItem = vi.spyOn(Storage.prototype, "setItem");
    const args: CreateReceiptArgs = {
      header: { "Idempotency-Key": "k", "X-Source": "ui" },
      body: { bars: [{ bar_no: "B-1", weight: kg("10000") }] },
    };
    const cases: { name: string; answer: () => Promise<CreateReceiptResponse>; kind: string; code?: string }[] = [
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
      fillRow(0, "004671", "30.441");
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
      if (c.name === "409") {
        expect(within(alert).getByText("Bar B-1 is allocated")).toBeTruthy();
        expect(within(alert).getByText("/bars/0/bar_no: allocated")).toBeTruthy();
      }
      expect(barInputs()[0].value, c.name).toBe("004671");
      expect(weightInputs()[0].value, c.name).toBe("30.441");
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
});

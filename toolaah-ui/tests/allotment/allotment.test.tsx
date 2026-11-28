import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { operations } from "../../src/api/gen";
import AllotmentScreenDefault, {
  AllotmentScreen,
  MAX_UPLOAD_BYTES,
  XLSX_CONTENT_TYPE,
  callAllotment,
  parsePlan,
  type AllotmentApi,
  type AllotmentError,
  type ApiResponse,
  type GetDocFileFn,
  type PartyFile,
  type RunAllotmentFn,
  type UploadManualAllotmentFn,
} from "../../src/screens/allotment";

type RunBody = operations["runAllotment"]["requestBody"]["content"]["application/json"];
type Accepted = operations["runAllotment"]["responses"][202]["content"]["application/json"];

const plan = (lines: { bar_id: number; trade_id: number; pinned: boolean }[]): ApiResponse => ({
  status: 200,
  body: { lines },
});

function makeApi(over: Partial<AllotmentApi> = {}) {
  const runAllotment = vi.fn<RunAllotmentFn>(async () => plan([]));
  const uploadManualAllotment = vi.fn<UploadManualAllotmentFn>(async () => plan([]));
  const getDocFile = vi.fn<GetDocFileFn>(async () => ({ status: 200, body: new Blob(["xlsx"]) }));
  return { runAllotment, uploadManualAllotment, getDocFile, ...over };
}

function deferred<T>() {
  let resolve!: (v: T) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

async function flush() {
  await act(async () => {
    await Promise.resolve();
  });
}

function fillForm(date: string, party: string, peti: string) {
  fireEvent.change(screen.getByLabelText("Date"), { target: { value: date } });
  fireEvent.change(screen.getByLabelText("Party id"), { target: { value: party } });
  fireEvent.change(screen.getByLabelText("Peti"), { target: { value: peti } });
}

const submit = () => screen.getByRole("button", { name: "Run allotment" });
const uploadInput = () => screen.getByLabelText("Path B sheet (.xlsx)") as HTMLInputElement;

function planRow(bar: string): HTMLElement {
  const list = screen.getByRole("list", { name: "Allotment plan" });
  const row = within(list)
    .getAllByRole("listitem")
    .find((li) => within(li).queryByText(`Bar ${bar}`));
  if (!row) throw new Error(`no row for bar ${bar}`);
  return row;
}

function pick(file: File) {
  fireEvent.change(uploadInput(), { target: { files: [file] } });
}

const PROBLEM = (status: number, code: string, extra: Record<string, unknown> = {}): ApiResponse => ({
  status,
  body: {
    type: `urn:toolaah:err:${code}`,
    title: code,
    status,
    code,
    code_num: 1,
    trace_id: "t-1",
    ...extra,
  },
});

const FILES: PartyFile[] = [
  { party_id: 7, party_name: "Usha", doc_id: 101, version: 1, state: "awaiting_yes" },
  { party_id: 8, party_name: "Ravi", doc_id: 202, version: 3, state: "sent" },
];

let setItem: ReturnType<typeof vi.spyOn>;

beforeEach(() => {
  setItem = vi.spyOn(Storage.prototype, "setItem");
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("AT-FR-84-a", () => {
  it("keeps the server's pinned bar marked after a re-run", async () => {
    const api = makeApi();
    api.runAllotment
      .mockResolvedValueOnce(
        plan([
          { bar_id: 1, trade_id: 10, pinned: true },
          { bar_id: 2, trade_id: 10, pinned: false },
        ]),
      )
      .mockResolvedValueOnce(
        plan([
          { bar_id: 1, trade_id: 10, pinned: true },
          { bar_id: 3, trade_id: 11, pinned: false },
        ]),
      );
    render(<AllotmentScreen api={api} files={[]} />);
    fillForm("2026-11-27", "7", "2");
    fireEvent.click(submit());
    await flush();
    expect(within(planRow("1")).queryByText("Pinned")).not.toBeNull();
    expect(within(planRow("2")).queryByText("Pinned")).toBeNull();

    fireEvent.click(submit());
    await flush();
    expect(api.runAllotment).toHaveBeenCalledTimes(2);
    expect(within(planRow("1")).queryByText("Pinned")).not.toBeNull();
    expect(within(planRow("3")).queryByText("Pinned")).toBeNull();
    expect(screen.queryByText("Bar 2")).toBeNull();
    const bars = within(screen.getByRole("list", { name: "Allotment plan" }))
      .getAllByRole("listitem")
      .map((li) => li.textContent);
    expect(bars[0]).toContain("Bar 1");
    expect(bars[1]).toContain("Bar 3");
    expect(bars[1]).toContain("Trade 11");
    // A new submit after a success never replays the old key.
    const [first, second] = api.runAllotment.mock.calls;
    expect(first[0].headers["Idempotency-Key"]).not.toBe(second[0].headers["Idempotency-Key"]);
  });
});

describe("AT-FR-112-a", () => {
  it("sends a valid xlsx once as the raw body and shows its plan", async () => {
    const api = makeApi();
    api.uploadManualAllotment.mockResolvedValueOnce(
      plan([
        { bar_id: 4671, trade_id: 5, pinned: true },
        { bar_id: 4672, trade_id: 5, pinned: true },
      ]),
    );
    render(<AllotmentScreen api={api} files={[]} />);
    expect(uploadInput().accept).toBe(".xlsx");
    const file = new File([new Uint8Array(1024)], "plan.xlsx");
    pick(file);
    await flush();
    expect(api.uploadManualAllotment).toHaveBeenCalledTimes(1);
    const req = api.uploadManualAllotment.mock.calls[0][0];
    expect(req.body).toBe(file);
    expect(req.contentType).toBe(XLSX_CONTENT_TYPE);
    expect(XLSX_CONTENT_TYPE).toBe("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
    expect(req.headers["Idempotency-Key"]).toBeTruthy();
    expect(req.headers["X-Source"]).toBe("ui");
    expect(within(planRow("4671")).queryByText("Pinned")).not.toBeNull();
    expect(within(planRow("4672")).queryByText("Pinned")).not.toBeNull();
    expect(api.runAllotment).not.toHaveBeenCalled();
  });

  it("refuses a non-xlsx file with a message and no call", () => {
    const api = makeApi();
    render(<AllotmentScreen api={api} files={[]} />);
    pick(new File(["a,b"], "plan.csv"));
    expect(screen.getByText("Choose an .xlsx file.")).toBeTruthy();
    expect(uploadInput().getAttribute("aria-invalid")).toBe("true");
    expect(api.uploadManualAllotment).not.toHaveBeenCalled();
  });

  it("accepts the extension in any case", async () => {
    const api = makeApi();
    render(<AllotmentScreen api={api} files={[]} />);
    pick(new File(["x"], "PLAN.XLSX"));
    await flush();
    expect(api.uploadManualAllotment).toHaveBeenCalledTimes(1);
  });

  it("refuses an xlsx over 10 MB with a message and no call", () => {
    const api = makeApi();
    render(<AllotmentScreen api={api} files={[]} />);
    const big = new File(["x"], "big.xlsx");
    Object.defineProperty(big, "size", { value: 10 * 1024 * 1024 + 1 });
    expect(MAX_UPLOAD_BYTES).toBe(10 * 1024 * 1024);
    pick(big);
    expect(screen.getByText("The file is over 10 MB.")).toBeTruthy();
    expect(api.uploadManualAllotment).not.toHaveBeenCalled();
  });
});

describe("AT-FR-115-a", () => {
  it("shows one row per party with its own file and downloads only that file", async () => {
    const api = makeApi();
    const createObjectURL = vi.fn(() => "blob:x");
    const revokeObjectURL = vi.fn();
    Object.assign(URL, { createObjectURL, revokeObjectURL });
    render(<AllotmentScreen api={api} files={FILES} />);
    const list = screen.getByRole("list", { name: "Party files" });
    const rows = within(list).getAllByRole("listitem");
    expect(rows).toHaveLength(2);
    expect(within(rows[0]).queryByText("Usha")).not.toBeNull();
    expect(within(rows[0]).queryByText("Ravi")).toBeNull();
    expect(within(rows[1]).queryByText("Ravi")).not.toBeNull();
    expect(within(rows[1]).queryByText("Usha")).toBeNull();
    expect(within(rows[1]).getByText("Sent")).toBeTruthy();

    fireEvent.click(within(rows[1]).getByRole("button", { name: /Download/ }));
    await flush();
    expect(api.getDocFile).toHaveBeenCalledTimes(1);
    expect(api.getDocFile).toHaveBeenCalledWith({ path: { id: 202, n: 3 } });
    expect(createObjectURL).toHaveBeenCalledTimes(1);
    expect(revokeObjectURL).toHaveBeenCalledWith("blob:x");
  });

  it("shows a download error on its own row only", async () => {
    const api = makeApi();
    api.getDocFile.mockResolvedValueOnce(PROBLEM(404, "NOT_FOUND"));
    render(<AllotmentScreen api={api} files={FILES} />);
    const rows = within(screen.getByRole("list", { name: "Party files" })).getAllByRole("listitem");
    fireEvent.click(within(rows[0]).getByRole("button", { name: /Download/ }));
    await flush();
    expect(within(rows[0]).getByRole("alert").textContent).toContain("NOT_FOUND");
    expect(within(rows[1]).queryByRole("alert")).toBeNull();
  });

  it("shows an empty state for no files", () => {
    render(<AllotmentScreen api={makeApi()} files={[]} />);
    expect(screen.getByText("No party files yet.")).toBeTruthy();
  });
});

describe("AT-FR-116-a", () => {
  it("never sends: no send or yes control, and buttons only download", async () => {
    const api = makeApi();
    Object.assign(URL, { createObjectURL: vi.fn(() => "blob:y"), revokeObjectURL: vi.fn() });
    const files: PartyFile[] = [FILES[0]];
    render(<AllotmentScreen api={api} files={files} />);
    expect(screen.getByText("Waiting for yes in the group; not sent")).toBeTruthy();
    expect(screen.getByText("Waiting for yes in the group; not sent").className).toContain("amber");
    expect(screen.queryAllByRole("button", { name: /send|yes/i })).toHaveLength(0);

    const others = screen.getAllByRole("button").filter((b) => b !== submit());
    let downloads = 0;
    for (const b of others) {
      if (/Download/.test(b.textContent ?? "")) downloads += 1;
      fireEvent.click(b);
      await flush();
    }
    expect(api.runAllotment).not.toHaveBeenCalled();
    expect(api.uploadManualAllotment).not.toHaveBeenCalled();
    expect(api.getDocFile).toHaveBeenCalledTimes(downloads);
    expect(api.getDocFile).toHaveBeenCalledWith({ path: { id: 101, n: 1 } });
  });
});

describe("allotment_implements_port_against_mock", () => {
  it("submits the exact body once with a key, even on double click", async () => {
    const api = makeApi();
    const pending = deferred<ApiResponse>();
    api.runAllotment.mockReturnValueOnce(pending.promise);
    render(<AllotmentScreenDefault api={api} files={[]} />);
    fillForm("2026-11-27", "7", "2");
    fireEvent.click(submit());
    fireEvent.click(submit());
    expect(submit()).toHaveProperty("disabled", true);
    expect(uploadInput().disabled).toBe(true);
    expect(screen.getByText("Running allotment…")).toBeTruthy();
    expect(api.runAllotment).toHaveBeenCalledTimes(1);
    const req = api.runAllotment.mock.calls[0][0];
    const body: RunBody = { date: "2026-11-27", party: 7, peti: 2 };
    expect(req.body).toEqual(body);
    expect(req.headers["Idempotency-Key"]).toMatch(/\S/);
    pending.resolve(plan([]));
    await flush();
    expect(submit()).toHaveProperty("disabled", false);
    expect(screen.getByText("The plan has no bars.")).toBeTruthy();
  });

  it("reuses the key on Retry and makes a new one after an edit", async () => {
    const api = makeApi();
    api.runAllotment.mockResolvedValueOnce(PROBLEM(503, "BUSY")).mockResolvedValueOnce(PROBLEM(503, "BUSY"));
    render(<AllotmentScreen api={api} files={[]} />);
    fillForm("2026-11-27", "7", "2");
    fireEvent.click(submit());
    await flush();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await flush();
    fillForm("2026-11-27", "7", "3");
    fireEvent.click(submit());
    await flush();
    const keys = api.runAllotment.mock.calls.map((c) => c[0].headers["Idempotency-Key"]);
    expect(keys).toHaveLength(3);
    expect(keys[1]).toBe(keys[0]);
    expect(keys[2]).not.toBe(keys[0]);
    expect(api.runAllotment.mock.calls[2][0].body).toEqual({ date: "2026-11-27", party: 7, peti: 3 });
  });

  it("reuses the upload key and file on Retry", async () => {
    const api = makeApi();
    api.uploadManualAllotment.mockResolvedValueOnce(PROBLEM(504, "DEADLINE"));
    render(<AllotmentScreen api={api} files={[]} />);
    const file = new File(["x"], "plan.xlsx");
    pick(file);
    await flush();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await flush();
    const calls = api.uploadManualAllotment.mock.calls;
    expect(calls).toHaveLength(2);
    expect(calls[1][0].body).toBe(file);
    expect(calls[1][0].headers["Idempotency-Key"]).toBe(calls[0][0].headers["Idempotency-Key"]);
  });

  it("shows a running job and makes no further call", async () => {
    const api = makeApi();
    const job: Accepted = { job_id: 42 };
    api.runAllotment.mockResolvedValueOnce({ status: 202, body: job });
    render(<AllotmentScreen api={api} files={[]} />);
    fillForm("2026-11-27", "7", "2");
    fireEvent.click(submit());
    await flush();
    await flush();
    expect(screen.getByText(/Allotment running/).textContent).toContain("42");
    expect(api.runAllotment).toHaveBeenCalledTimes(1);
    expect(api.uploadManualAllotment).not.toHaveBeenCalled();
    expect(api.getDocFile).not.toHaveBeenCalled();
  });

  it("shows an in-progress replay without an id", async () => {
    const api = makeApi();
    const busy: Accepted = { state: "IN_PROGRESS" };
    api.runAllotment.mockResolvedValueOnce({ status: 202, body: busy });
    render(<AllotmentScreen api={api} files={[]} />);
    fillForm("2026-11-27", "7", "2");
    fireEvent.click(submit());
    await flush();
    expect(screen.getByText("Allotment already running")).toBeTruthy();
    expect(api.runAllotment).toHaveBeenCalledTimes(1);
  });

  it("shows field errors and makes no call for a bad form", () => {
    const api = makeApi();
    render(<AllotmentScreen api={api} files={[]} />);
    fillForm("", "0", "1.5");
    fireEvent.click(submit());
    expect(api.runAllotment).not.toHaveBeenCalled();
    const party = screen.getByLabelText("Party id");
    const peti = screen.getByLabelText("Peti");
    const date = screen.getByLabelText("Date");
    for (const input of [party, peti, date]) {
      expect(input.getAttribute("aria-invalid")).toBe("true");
      const id = input.getAttribute("aria-describedby");
      expect(id && document.getElementById(id)?.textContent).toBeTruthy();
    }
    expect(screen.getByText("Party id must be a whole number of 1 or more.")).toBeTruthy();
    expect(screen.getByText("Peti must be a whole number of 1 or more.")).toBeTruthy();
    expect(screen.getByText("Choose a date.")).toBeTruthy();
  });

  it("starts idle", () => {
    render(<AllotmentScreen api={makeApi()} files={[]} />);
    expect(screen.getByText("No plan yet. Run an allotment or upload a Path B sheet.")).toBeTruthy();
  });
});

describe("allotment_errors_typed_zero_writes", () => {
  const BEFORE = plan([{ bar_id: 9, trade_id: 90, pinned: true }]);
  const CASES: {
    name: string;
    answer: () => Promise<ApiResponse>;
    kind: AllotmentError["kind"];
    code?: string;
  }[] = [
    { name: "401", answer: async () => PROBLEM(401, "UNAUTHORIZED"), kind: "PROBLEM", code: "UNAUTHORIZED" },
    {
      name: "409",
      answer: async () =>
        PROBLEM(409, "BAR_ALLOCATED", {
          detail: "1 bar refused",
          fields: [{ path: "bar/004671", rule: "already given to Usha" }],
        }),
      kind: "PROBLEM",
      code: "BAR_ALLOCATED",
    },
    {
      name: "413",
      answer: async () => PROBLEM(413, "PAYLOAD_TOO_LARGE"),
      kind: "PROBLEM",
      code: "PAYLOAD_TOO_LARGE",
    },
    {
      name: "422",
      answer: async () => PROBLEM(422, "WEIGHT_TOLERANCE", { detail: "over tolerance" }),
      kind: "PROBLEM",
      code: "WEIGHT_TOLERANCE",
    },
    { name: "500", answer: async () => PROBLEM(500, "INTERNAL"), kind: "PROBLEM", code: "INTERNAL" },
    { name: "503", answer: async () => PROBLEM(503, "BUSY"), kind: "PROBLEM", code: "BUSY" },
    { name: "504", answer: async () => PROBLEM(504, "DEADLINE"), kind: "PROBLEM", code: "DEADLINE" },
    { name: "network", answer: async () => Promise.reject(new TypeError("Failed to fetch")), kind: "NETWORK" },
    { name: "bad shape", answer: async () => ({ status: 200, body: { foo: 1 } }), kind: "PLAN_SHAPE" },
    { name: "non-problem 500", answer: async () => ({ status: 500, body: "oops" }), kind: "UNEXPECTED_RESPONSE" },
  ];

  for (const c of CASES) {
    it(`maps ${c.name} to ${c.kind}, keeps the plan, writes nothing`, async () => {
      const result = await callAllotment(c.answer);
      expect(result.ok).toBe(false);
      if (result.ok) return;
      expect(result.error.kind).toBe(c.kind);
      if (c.code) expect(result.error.kind === "PROBLEM" && result.error.code).toBe(c.code);

      const api = makeApi();
      api.runAllotment.mockResolvedValueOnce(BEFORE).mockImplementationOnce(c.answer);
      render(<AllotmentScreen api={api} files={FILES} />);
      fillForm("2026-11-27", "7", "2");
      fireEvent.click(submit());
      await flush();
      fireEvent.click(submit());
      await flush();
      const alert = screen.getByRole("alert");
      expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
      if (c.code) expect(alert.textContent).toContain(c.code);
      if (c.name === "409") {
        expect(alert.textContent).toContain("1 bar refused");
        const line = within(alert).getByText(/004671/);
        expect(line.textContent).toContain("already given to Usha");
      }
      expect(within(planRow("9")).queryByText("Pinned")).not.toBeNull();
      expect(screen.queryByText(/saved/i)).toBeNull();
      await flush();
      expect(api.runAllotment).toHaveBeenCalledTimes(2);
      expect(api.uploadManualAllotment).not.toHaveBeenCalled();
      expect(api.getDocFile).not.toHaveBeenCalled();
      expect(setItem).not.toHaveBeenCalled();
    });
  }

  it("maps a 202 with a bad body to UNEXPECTED_RESPONSE", async () => {
    const result = await callAllotment(async () => ({ status: 202, body: { nope: true } }));
    expect(!result.ok && result.error.kind).toBe("UNEXPECTED_RESPONSE");
  });

  it("maps client-side file checks to VALIDATION", () => {
    const api = makeApi();
    render(<AllotmentScreen api={api} files={[]} />);
    pick(new File(["x"], "plan.csv"));
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
    expect(setItem).not.toHaveBeenCalled();
  });
});

describe("parsePlan", () => {
  it("accepts an empty plan and digit-string ids", () => {
    expect(parsePlan({ lines: [] })).toEqual({ ok: true, plan: { lines: [] } });
    expect(parsePlan({ lines: [{ bar_id: "9007199254740993", trade_id: 2, pinned: false }] })).toEqual({
      ok: true,
      plan: { lines: [{ bar_id: "9007199254740993", trade_id: 2, pinned: false }] },
    });
  });

  it("returns PLAN_SHAPE without throwing for bad bodies", () => {
    const bad: unknown[] = [
      null,
      {},
      { lines: [{ bar_id: 1 }] },
      { lines: [{ bar_id: 1, trade_id: 2, pinned: "yes" }] },
      { lines: [{ bar_id: 1.5, trade_id: 2, pinned: true }] },
      { lines: [{ bar_id: "12a", trade_id: 2, pinned: true }] },
      "lines",
    ];
    for (const body of bad) {
      const r = parsePlan(body);
      expect(r.ok).toBe(false);
      expect(!r.ok && r.error.kind).toBe("PLAN_SHAPE");
    }
  });
});

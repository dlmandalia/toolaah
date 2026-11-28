import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import TodayEodDefault, {
  MAX_EOD_FILE_BYTES,
  TodayEodCheck,
  callEod,
  kolkataToday,
  parseEodResult,
  type EodAnswer,
  type EodRequest,
  type RunEod,
} from "../../src/screens/today_eod";

// The factory host is shared by many jobs; under load a render can stall past vitest's 5 s default.
vi.setConfig({ testTimeout: 30_000 });

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

const DATE = "2026-11-27";

const FOUR = {
  date: DATE,
  mismatches: [
    { kind: "MISSING", detail: "INV-1" },
    { kind: "ALTERED", detail: "INV-2" },
    { kind: "EXTRA", detail: "DO-3" },
    { kind: "VALUE_DIFF", detail: "INV-4 Rs 2" },
  ],
};

const KINDS = ["MISSING", "ALTERED", "EXTRA", "VALUE_DIFF"] as const;

function dayFile(name = "day.xlsx", size = 1024): File {
  return new File([new Uint8Array(size)], name);
}

function problem(status: number, code: string, detail?: string) {
  return {
    type: "about:blank",
    title: code,
    status,
    code,
    code_num: 1000 + status,
    trace_id: `trace-${status}`,
    ...(detail === undefined ? {} : { detail }),
  };
}

function answer(status: number, body: unknown): Promise<EodAnswer> {
  return Promise.resolve({ status, body });
}

function deferred() {
  let resolve: (a: EodAnswer) => void = () => {};
  const promise = new Promise<EodAnswer>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

function runCheck() {
  return screen.getByRole("button", { name: "Run check" });
}

function chooseFile(file: File) {
  fireEvent.change(screen.getByLabelText("Day file"), { target: { files: [file] } });
}

async function submit() {
  await act(async () => {
    fireEvent.click(runCheck());
  });
}

function count(kind: (typeof KINDS)[number]) {
  return screen.getByTestId(`eod-count-${kind}`).textContent;
}

function findingRows() {
  return screen.queryAllByTestId("eod-finding");
}

describe("AT-FR-28-a", () => {
  it("shows four findings grouped by kind, then no differences for the Rs 1 case", async () => {
    const runEod = vi
      .fn<RunEod>()
      .mockReturnValueOnce(answer(200, FOUR))
      .mockReturnValueOnce(answer(200, { date: DATE, mismatches: [] }));
    render(<TodayEodCheck runEod={runEod} today={DATE} />);
    chooseFile(dayFile());
    await submit();

    expect(screen.getAllByTestId("eod-count-label").map((n) => n.textContent)).toEqual([
      "Missing",
      "Altered",
      "Extra",
      "Value diff",
    ]);
    for (const kind of KINDS) expect(count(kind)).toBe("1");
    expect(findingRows()).toHaveLength(4);
    const groups = screen.getAllByTestId("eod-group");
    expect(groups.map((g) => within(g).getByRole("heading").textContent)).toEqual([
      "Missing",
      "Altered",
      "Extra",
      "Value diff",
    ]);
    expect(groups.map((g) => within(g).getAllByTestId("eod-detail").map((d) => d.textContent))).toEqual([
      ["INV-1"],
      ["INV-2"],
      ["DO-3"],
      ["INV-4 Rs 2"],
    ]);
    for (const row of findingRows()) {
      expect(row.querySelector(".badge.amber")).not.toBeNull();
    }

    await submit();
    expect(runEod).toHaveBeenCalledTimes(2);
    expect(findingRows()).toHaveLength(0);
    for (const kind of KINDS) expect(count(kind)).toBe("0");
    expect(screen.getByText(`No differences for ${DATE}`)).toBeTruthy();
  });

  it("keeps server order within a kind and drops nothing", async () => {
    const body = {
      date: DATE,
      mismatches: [
        { kind: "EXTRA", detail: "DO-9" },
        { kind: "MISSING", detail: "INV-7" },
        { kind: "EXTRA", detail: "DO-1" },
        { kind: "EXTRA", detail: "DO-1" },
      ],
    };
    render(<TodayEodCheck runEod={() => answer(200, body)} today={DATE} />);
    chooseFile(dayFile());
    await submit();
    expect(count("MISSING")).toBe("1");
    expect(count("ALTERED")).toBe("0");
    expect(count("EXTRA")).toBe("3");
    expect(count("VALUE_DIFF")).toBe("0");
    expect(screen.getAllByTestId("eod-detail").map((d) => d.textContent)).toEqual([
      "INV-7",
      "DO-9",
      "DO-1",
      "DO-1",
    ]);
  });
});

describe("today_eod_implements_port_against_mock", () => {
  it("is the default export too", () => {
    expect(TodayEodDefault).toBe(TodayEodCheck);
  });

  it("starts idle with Run check disabled and makes no call", async () => {
    const runEod = vi.fn<RunEod>();
    render(<TodayEodCheck runEod={runEod} today={DATE} />);
    expect((screen.getByLabelText("Business date") as HTMLInputElement).value).toBe(DATE);
    const input = screen.getByLabelText("Day file") as HTMLInputElement;
    expect(input.type).toBe("file");
    expect(input.multiple).toBe(false);
    expect(input.hasAttribute("accept")).toBe(false);
    expect((runCheck() as HTMLButtonElement).disabled).toBe(true);
    await submit();
    expect(runEod).toHaveBeenCalledTimes(0);
  });

  it("defaults the date to today in Asia/Kolkata", () => {
    expect(kolkataToday(new Date("2026-11-27T18:29:59Z"))).toBe("2026-11-27");
    expect(kolkataToday(new Date("2026-11-27T20:00:00Z"))).toBe("2026-11-28");
    render(<TodayEodCheck runEod={vi.fn<RunEod>()} />);
    expect((screen.getByLabelText("Business date") as HTMLInputElement).value).toBe(kolkataToday());
  });

  it("disables Run check when the date is empty", () => {
    render(<TodayEodCheck runEod={vi.fn<RunEod>()} today={DATE} />);
    chooseFile(dayFile());
    expect((runCheck() as HTMLButtonElement).disabled).toBe(false);
    fireEvent.change(screen.getByLabelText("Business date"), { target: { value: "" } });
    expect((runCheck() as HTMLButtonElement).disabled).toBe(true);
  });

  it("calls runEod once with the date, the same File and a key; a double click gives one call", async () => {
    const pending = deferred();
    const runEod = vi.fn<RunEod>().mockReturnValue(pending.promise);
    render(<TodayEodCheck runEod={runEod} today={DATE} />);
    const file = dayFile();
    chooseFile(file);
    expect(screen.getByText("day.xlsx")).toBeTruthy();

    await act(async () => {
      fireEvent.click(runCheck());
      fireEvent.click(runCheck());
    });
    expect((runCheck() as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByRole("status").textContent).toContain("Checking");
    await submit();
    expect(runEod).toHaveBeenCalledTimes(1);
    const req = runEod.mock.calls[0][0];
    expect(req.date).toBe(DATE);
    expect(req.file).toBe(file);
    expect(typeof req.idempotencyKey).toBe("string");
    expect(req.idempotencyKey.length).toBeGreaterThan(0);

    await act(async () => pending.resolve({ status: 200, body: FOUR }));
    expect(findingRows()).toHaveLength(4);
    expect((runCheck() as HTMLButtonElement).disabled).toBe(false);
  });

  it("reuses the key on Retry after 503 and uses a new key after the file or date changes", async () => {
    const runEod = vi.fn<RunEod>().mockImplementation(() => answer(503, problem(503, "BUSY")));
    render(<TodayEodCheck runEod={runEod} today={DATE} />);
    chooseFile(dayFile());
    await submit();
    await act(async () => {
      fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    });
    expect(runEod).toHaveBeenCalledTimes(2);
    const first = runEod.mock.calls[0][0].idempotencyKey;
    expect(runEod.mock.calls[1][0].idempotencyKey).toBe(first);

    chooseFile(dayFile("other.xlsx"));
    await submit();
    const third = runEod.mock.calls[2][0].idempotencyKey;
    expect(third).not.toBe(first);

    fireEvent.change(screen.getByLabelText("Business date"), { target: { value: "2026-11-26" } });
    await submit();
    expect(runEod.mock.calls[3][0].date).toBe("2026-11-26");
    expect(runEod.mock.calls[3][0].idempotencyKey).not.toBe(third);
  });

  it("shows Check in progress on 202 and makes no further call", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const runEod = vi.fn<RunEod>().mockReturnValue(answer(202, { state: "IN_PROGRESS" }));
    render(<TodayEodCheck runEod={runEod} today={DATE} />);
    chooseFile(dayFile());
    await submit();
    expect(screen.getByRole("status").textContent).toBe("Check in progress");
    await act(async () => {
      await vi.advanceTimersByTimeAsync(15_000);
    });
    expect(runEod).toHaveBeenCalledTimes(1);
    expect(findingRows()).toHaveLength(0);
  });

  it("refuses a file over 10 MB before any call", async () => {
    const runEod = vi.fn<RunEod>();
    render(<TodayEodCheck runEod={runEod} today={DATE} />);
    chooseFile(dayFile("big.xlsx", 10 * 1024 * 1024 + 1));
    await submit();
    expect(runEod).toHaveBeenCalledTimes(0);
    const alert = screen.getByRole("alert");
    expect(alert.textContent).toContain("10 MB");
    const input = screen.getByLabelText("Day file");
    expect(input.getAttribute("aria-invalid")).toBe("true");
    expect(input.getAttribute("aria-describedby")).toContain(alert.id);
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  });

  it("accepts a file of exactly 10 MB", async () => {
    const out = await callEod(() => answer(200, { date: DATE, mismatches: [] }), {
      date: DATE,
      file: dayFile("edge.xlsx", MAX_EOD_FILE_BYTES),
      idempotencyKey: "k",
    });
    expect(out.ok).toBe(true);
  });

  it("renders a hostile detail as literal text", async () => {
    const detail = "<img src=x onerror=alert(1)>";
    const body = { date: DATE, mismatches: [{ kind: "ALTERED", detail }] };
    const { container } = render(<TodayEodCheck runEod={() => answer(200, body)} today={DATE} />);
    chooseFile(dayFile("<b>x<b>.xlsx"));
    await submit();
    expect(screen.getByText(detail)).toBeTruthy();
    expect(screen.getByText("<b>x<b>.xlsx")).toBeTruthy();
    expect(container.querySelector("img")).toBeNull();
    expect(container.querySelector("b")).toBeNull();
  });

  it("never reads the file", async () => {
    const file = dayFile();
    const reads = [
      vi.spyOn(file, "text"),
      vi.spyOn(file, "arrayBuffer"),
      vi.spyOn(file, "stream"),
    ];
    render(<TodayEodCheck runEod={() => answer(200, FOUR)} today={DATE} />);
    chooseFile(file);
    await submit();
    for (const spy of reads) expect(spy).not.toHaveBeenCalled();
  });
});

type ErrorCase = {
  name: string;
  run: RunEod;
  kind: string;
  code?: string;
  shows?: string[];
};

const ERROR_CASES: ErrorCase[] = [
  { name: "401", run: () => answer(401, problem(401, "UNAUTHORIZED")), kind: "PROBLEM", code: "UNAUTHORIZED" },
  {
    name: "422",
    run: () => answer(422, problem(422, "VALIDATION", "file has no rows")),
    kind: "PROBLEM",
    code: "VALIDATION",
    shows: ["VALIDATION", "file has no rows"],
  },
  { name: "500", run: () => answer(500, problem(500, "INTERNAL")), kind: "PROBLEM", code: "INTERNAL" },
  { name: "503", run: () => answer(503, problem(503, "BUSY")), kind: "PROBLEM", code: "BUSY" },
  { name: "504", run: () => answer(504, problem(504, "DEADLINE")), kind: "PROBLEM", code: "DEADLINE" },
  { name: "network", run: () => Promise.reject(new TypeError("Failed to fetch")), kind: "NETWORK" },
  { name: "200 {foo:1}", run: () => answer(200, { foo: 1 }), kind: "RESULT_SHAPE" },
  {
    name: "200 MISMATCH item",
    run: () => answer(200, { date: DATE, mismatches: [{ kind: "MISMATCH", detail: "x" }] }),
    kind: "RESULT_SHAPE",
  },
  { name: "418", run: () => answer(418, { teapot: true }), kind: "UNEXPECTED_RESPONSE" },
  { name: "503 non-problem body", run: () => answer(503, "busy"), kind: "UNEXPECTED_RESPONSE" },
  { name: "202 other body", run: () => answer(202, { state: "DONE" }), kind: "UNEXPECTED_RESPONSE" },
];

const REQ: EodRequest = { date: DATE, file: new File(["x"], "day.xlsx"), idempotencyKey: "key-1" };

describe("today_eod_errors_typed_zero_writes", () => {
  for (const c of ERROR_CASES) {
    it(`maps ${c.name} to ${c.kind} with the error state, Retry and no writes`, async () => {
      const setItem = vi.spyOn(Storage.prototype, "setItem");

      const out = await callEod(c.run, REQ);
      expect(out.ok).toBe(false);
      if (out.ok) return;
      expect(out.error.kind).toBe(c.kind);
      if (c.code !== undefined) {
        expect(out.error.kind === "PROBLEM" && out.error.code).toBe(c.code);
      }

      const runEod = vi.fn<RunEod>().mockReturnValueOnce(answer(200, FOUR)).mockImplementation(c.run);
      render(<TodayEodCheck runEod={runEod} today={DATE} />);
      chooseFile(dayFile());
      await submit();
      expect(findingRows()).toHaveLength(4);

      await submit();
      expect(runEod).toHaveBeenCalledTimes(2);
      const alert = screen.getByRole("alert");
      for (const text of c.shows ?? []) expect(alert.textContent).toContain(text);
      expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
      expect(findingRows()).toHaveLength(0);
      expect(screen.queryByTestId("eod-count-MISSING")).toBeNull();

      await act(async () => {
        await new Promise((r) => setTimeout(r, 20));
      });
      expect(runEod).toHaveBeenCalledTimes(2);
      expect(setItem).toHaveBeenCalledTimes(0);
    });
  }

  it("maps a too-large file to VALIDATION without calling", async () => {
    const run = vi.fn<RunEod>();
    const out = await callEod(run, { ...REQ, file: dayFile("big.xlsx", MAX_EOD_FILE_BYTES + 1) });
    expect(out.ok === false && out.error.kind).toBe("VALIDATION");
    expect(run).toHaveBeenCalledTimes(0);
  });

  it("maps 200 and 202 answers to success outcomes", async () => {
    expect(await callEod(() => answer(200, FOUR), REQ)).toEqual({
      ok: true,
      value: { state: "DONE", result: FOUR },
    });
    expect(await callEod(() => answer(202, { state: "IN_PROGRESS" }), REQ)).toEqual({
      ok: true,
      value: { state: "IN_PROGRESS" },
    });
  });

  it("returns the problem's status, code, detail and trace_id", async () => {
    const out = await callEod(() => answer(422, problem(422, "VALIDATION", "file has no rows")), REQ);
    expect(out).toEqual({
      ok: false,
      error: { kind: "PROBLEM", status: 422, code: "VALIDATION", detail: "file has no rows", trace_id: "trace-422" },
    });
  });
});

describe("parseEodResult", () => {
  it("accepts an empty result", () => {
    expect(parseEodResult({ date: DATE, mismatches: [] })).toEqual({
      ok: true,
      value: { date: DATE, mismatches: [] },
    });
  });

  it("accepts the four kinds", () => {
    expect(parseEodResult(FOUR)).toEqual({ ok: true, value: FOUR });
  });

  const bad: [string, unknown][] = [
    ["null", null],
    ["{}", {}],
    ["no mismatches", { date: DATE }],
    ["item without detail", { date: DATE, mismatches: [{ kind: "MISSING" }] }],
    ["unknown kind", { date: DATE, mismatches: [{ kind: "OTHER", detail: "x" }] }],
    ["MISMATCH kind", { date: DATE, mismatches: [{ kind: "MISMATCH", detail: "x" }] }],
    ["date not a string", { date: 20261127, mismatches: [] }],
    ["mismatches not an array", { date: DATE, mismatches: {} }],
    ["item not an object", { date: DATE, mismatches: ["x"] }],
    ["array body", []],
    ["string body", "ok"],
  ];
  for (const [name, body] of bad) {
    it(`returns RESULT_SHAPE for ${name} without throwing`, () => {
      expect(parseEodResult(body)).toEqual({ ok: false, error: { kind: "RESULT_SHAPE" } });
    });
  }
});

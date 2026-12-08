import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { DoScreen, callFile, callWrite, parseDoView } from "../../src/screens/do";
import type { DocFileResult, DoWriteResult } from "../../src/screens/do";
import {
  CHECK_IDS,
  MISMATCH,
  RATE_MISSING,
  SHA_A,
  SHA_B,
  SHA_C,
  baseView,
  file,
  inProgress,
  mockClient,
  otherCalls,
  problem,
  refused,
  saved,
  totalCalls,
  withCheck,
  withPart,
  type MockClient,
} from "./helpers";

let setItem: ReturnType<typeof vi.spyOn>;

beforeEach(() => {
  setItem = vi.spyOn(Storage.prototype, "setItem");
  URL.createObjectURL = vi.fn(() => "blob:do-test");
  URL.revokeObjectURL = vi.fn();
  vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

const clients: MockClient[] = [];

function renderDo(view: unknown, client: MockClient = mockClient()) {
  clients.push(client);
  const result = render(<DoScreen client={client} view={view} />);
  return { ...result, client };
}

function button(name: string | RegExp): HTMLButtonElement {
  return screen.getByRole("button", { name }) as HTMLButtonElement;
}

function rows(panel: string): HTMLElement[] {
  const heading = screen.getByRole("heading", { name: panel });
  const section = heading.closest(".panel") as HTMLElement;
  return Array.from(section.querySelectorAll<HTMLElement>(".row"));
}

const ver = (version: number, number: string, state: string, sha256: string, burned = false) => ({
  doc_id: 70,
  version,
  number,
  state,
  sha256,
  burned,
});

describe("AT-FR-26-a", () => {
  it("lists versions newest first, keeps the full sha256 in title and marks only the issued one current", () => {
    const view = { ...baseView(), do_id: 9, do_number: "77-R1", versions: [ver(1, "77", "SUPERSEDED", SHA_A), ver(2, "77-R1", "ISSUED", SHA_B)] };
    renderDo(view);
    const [v2, v1] = rows("Versions");
    expect(v2.textContent).toContain("v2");
    expect(v1.textContent).toContain("v1");
    expect(v1.textContent).toContain("Superseded");
    const sha = within(v1).getByTitle(SHA_A);
    expect(sha.getAttribute("title")).toBe(SHA_A);
    expect(sha.textContent).toBe(SHA_A.slice(0, 12));
    expect(v2.textContent).toContain("Current");
    expect(v1.textContent).not.toContain("Current");
  });
});

describe("AT-FR-89-a", () => {
  for (const invoice of [null, ""]) {
    it(`refuses a DO with invoice_no ${JSON.stringify(invoice)}`, () => {
      const { client } = renderDo({ ...baseView(), invoice_no: invoice });
      expect(button("Create DO").disabled).toBe(true);
      expect(screen.getByText("No invoice no.")).toBeTruthy();
      fireEvent.click(button("Create DO"));
      expect(client.createDo).toHaveBeenCalledTimes(0);
    });
  }

  it("creates once with an invoice no. linked", async () => {
    const { client } = renderDo(baseView());
    expect(screen.getByText("Invoice GST/26-27/77")).toBeTruthy();
    expect(screen.getByText("No DO number yet")).toBeTruthy();
    fireEvent.click(button("Create DO"));
    await screen.findByText("DO 55 · version 1");
    expect(client.createDo).toHaveBeenCalledTimes(1);
  });
});

describe("AT-FR-90-a", () => {
  for (const id of ["price_fixed", "invoice_linked", "invoice_bars_match", "invoice_totals_match", "collector_matches"]) {
    it(`blocks Create when ${id} fails`, () => {
      const { client } = renderDo(withCheck(baseView(), id, false, `r-${id}`));
      expect(button("Create DO").disabled).toBe(true);
      expect(screen.getByText(`r-${id}`)).toBeTruthy();
      expect(screen.getByText("DO blocked")).toBeTruthy();
      fireEvent.click(button("Create DO"));
      expect(totalCalls(client)).toBe(0);
    });
  }

  it("shows the Aadhaar last 4 only, in the DOM and in the parsed view", () => {
    const { container } = renderDo(baseView());
    expect(screen.getByText("9012")).toBeTruthy();
    expect(container.textContent).toContain("Ravi Kumar · Aadhaar ••••9012");
    expect(container.innerHTML).not.toContain("12345678");
    expect(container.innerHTML).not.toContain("5678");
    const parsed = parseDoView(baseView());
    expect(parsed.ok).toBe(true);
    if (!parsed.ok) return;
    expect(parsed.view.collector).toEqual({ name: "Ravi Kumar", aadhaar_last4: "9012" });
    expect(JSON.stringify(parsed.view)).not.toContain("5678");
  });
});

describe("AT-FR-91-a", () => {
  for (const id of ["one_issuer", "one_company", "one_logistics"]) {
    it(`blocks Create when ${id} fails`, () => {
      const { client } = renderDo(withCheck(baseView(), id, false, "mixed"));
      expect(button("Create DO").disabled).toBe(true);
      fireEvent.click(button("Create DO"));
      expect(totalCalls(client)).toBe(0);
    });
  }

  it("allows different rates and sends both trade ids", async () => {
    const view = { ...baseView(), trades: [{ trade_id: 10, rate: "94000" }, { trade_id: 11, rate: "94600" }] };
    const { client } = renderDo(view);
    expect(screen.getByText(/94600/)).toBeTruthy();
    expect(button("Create DO").disabled).toBe(false);
    fireEvent.click(button("Create DO"));
    await screen.findByText("DO 55 · version 1");
    expect(client.createDo).toHaveBeenCalledTimes(1);
    expect(client.createDo.mock.calls[0][0].body.trade_ids).toEqual([10, 11]);
  });
});

describe("AT-FR-99-a", () => {
  it("shows -R numbers as handed in and marks burned numbers", () => {
    const view = {
      ...baseView(),
      do_id: 9,
      do_number: "77-R2",
      versions: [ver(1, "77", "SUPERSEDED", SHA_A, true), ver(2, "77-R1", "SUPERSEDED", SHA_B, true), ver(3, "77-R2", "ISSUED", SHA_C)],
    };
    renderDo(view);
    const [r2, r1, r0] = rows("Versions");
    expect(within(r0).getByText("77")).toBeTruthy();
    expect(within(r1).getByText("77-R1")).toBeTruthy();
    expect(within(r2).getByText("77-R2")).toBeTruthy();
    expect(r0.textContent).toContain("Burned, not reused");
    expect(r1.textContent).toContain("Burned, not reused");
    expect(r2.textContent).not.toContain("Burned, not reused");
    expect(r2.textContent).toContain("Current");
    expect(r1.textContent).not.toContain("Current");
  });

  it("shows a series conflict and nothing as created", async () => {
    const client = mockClient({ create: [refused(409, "SERIES_CONFLICT", "number 77 already used")] });
    renderDo(baseView(), client);
    fireEvent.click(button("Create DO"));
    await screen.findByText("Number already used");
    expect(screen.getByText("number 77 already used")).toBeTruthy();
    expect(screen.queryByText(/^DO \d+ · version/)).toBeNull();
  });
});

describe("AT-FR-118-a", () => {
  it("lists the four pack parts in order", () => {
    renderDo(baseView());
    const labels = rows("Pack").map((r) => r.querySelector("span")?.textContent);
    expect(labels).toEqual(["DO", "Packing list", "Authority letter", "Collector ID"]);
  });

  it("blocks Create and Approve when a part is missing", () => {
    const { client } = renderDo({ ...withPart(baseView(), "PACKING_LIST", false), do_id: 9 });
    expect(screen.getByText("Blocked: missing Packing list")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Create DO" })).toBeNull();
    expect(button("Approve DO").disabled).toBe(true);
    fireEvent.click(button("Approve DO"));
    expect(totalCalls(client)).toBe(0);

    cleanup();
    const second = renderDo(withPart(baseView(), "PACKING_LIST", false));
    expect(button("Create DO").disabled).toBe(true);
    fireEvent.click(button("Create DO"));
    expect(totalCalls(second.client)).toBe(0);
  });

  it("shows a server BLOCKED_DO refusal and has no send control", async () => {
    const client = mockClient({ create: [refused(422, "BLOCKED_DO", "pack part missing")] });
    renderDo(baseView(), client);
    fireEvent.click(button("Create DO"));
    await screen.findByText("pack part missing");
    const alert = screen.getByRole("alert");
    expect(alert.textContent).toContain("DO blocked");
    expect(alert.textContent).toContain("BLOCKED_DO");
    expect(screen.queryByRole("button", { name: /send/i })).toBeNull();
  });
});

describe("do_implements_port_against_mock", () => {
  it("creates with the generated body and headers, one call per double click", async () => {
    let resolve: (r: DoWriteResult) => void = () => {};
    const pending = new Promise<DoWriteResult>((r) => (resolve = r));
    const client = mockClient();
    client.createDo.mockImplementationOnce(() => pending);
    renderDo(baseView(), client);
    fireEvent.click(button("Create DO"));
    fireEvent.click(button("Create DO"));
    expect(button("Create DO").disabled).toBe(true);
    expect(client.createDo).toHaveBeenCalledTimes(1);
    const args = client.createDo.mock.calls[0][0];
    expect(args.body).toEqual({ trade_ids: [10, 11], vault_id: 3 });
    expect(args.header["Idempotency-Key"]).toMatch(/\S/);
    expect(args.header["X-Source"]).toBe("ui");
    await act(async () => resolve(saved(55, 1)));
    expect(screen.getByText("DO 55 · version 1")).toBeTruthy();

    fireEvent.click(button("Approve DO"));
    await waitFor(() => expect(client.approveDo).toHaveBeenCalledTimes(1));
    const approve = client.approveDo.mock.calls[0][0];
    expect(approve.path.id).toBe(55);
    expect(approve.header["X-Source"]).toBe("ui");
    expect(approve.header["Idempotency-Key"]).toMatch(/\S/);
    expect(approve.header["Idempotency-Key"]).not.toBe(args.header["Idempotency-Key"]);
    await screen.findByText("DO 55 · version 2");
  });

  it("reuses the key on Retry after 503 and stops at 202", async () => {
    const client = mockClient({ create: [refused(503, "BUSY"), inProgress] });
    renderDo(baseView(), client);
    fireEvent.click(button("Create DO"));
    await screen.findByRole("alert");
    expect(client.createDo).toHaveBeenCalledTimes(1);
    fireEvent.click(button("Retry"));
    await screen.findByText("In progress");
    expect(client.createDo).toHaveBeenCalledTimes(2);
    const [first, second] = client.createDo.mock.calls.map((c) => c[0].header["Idempotency-Key"]);
    expect(second).toBe(first);
    await new Promise((r) => setTimeout(r, 30));
    expect(totalCalls(client)).toBe(2);
  });

  it("uses a fresh key for a new submit", async () => {
    const client = mockClient({ create: [refused(503, "BUSY"), refused(503, "BUSY")] });
    renderDo(baseView(), client);
    fireEvent.click(button("Create DO"));
    await screen.findByRole("alert");
    fireEvent.click(button("Create DO"));
    await waitFor(() => expect(client.createDo).toHaveBeenCalledTimes(2));
    const [first, second] = client.createDo.mock.calls.map((c) => c[0].header["Idempotency-Key"]);
    expect(second).not.toBe(first);
  });

  it("approves the view's DO when there is no create in this session", async () => {
    const { client } = renderDo({ ...baseView(), do_id: "9007199254740993", do_number: "77" });
    expect(screen.queryByRole("button", { name: "Create DO" })).toBeNull();
    fireEvent.click(button("Approve DO"));
    await waitFor(() => expect(client.approveDo).toHaveBeenCalledTimes(1));
    expect(client.approveDo.mock.calls[0][0].path.id).toBe("9007199254740993");
  });

  it("downloads a version and a present pack part through getDocFile", async () => {
    const view = { ...baseView(), do_id: 9, do_number: "77", versions: [{ ...ver(1, "77", "ISSUED", SHA_A), doc_id: 80 }] };
    const { client } = renderDo(view);
    fireEvent.click(button("Download v1"));
    await waitFor(() => expect(client.getDocFile).toHaveBeenCalledTimes(1));
    expect(client.getDocFile.mock.calls[0][0].path).toEqual({ id: 80, n: 1 });
    await waitFor(() => expect(URL.createObjectURL).toHaveBeenCalledTimes(1));
    fireEvent.click(button("Download Packing list"));
    await waitFor(() => expect(client.getDocFile).toHaveBeenCalledTimes(2));
    expect(client.getDocFile.mock.calls[1][0].path).toEqual({ id: 71, n: 1 });
    expect(screen.queryByRole("button", { name: "Download Collector ID" })).toBeNull();
  });

  it("shows No DO yet with zero versions", () => {
    renderDo(baseView());
    expect(screen.getByText("No DO yet")).toBeTruthy();
  });

  it("the mock clients saw only createDo, approveDo and getDocFile", () => {
    expect(clients.length).toBeGreaterThan(0);
    expect(clients.reduce((n, c) => n + otherCalls(c), 0)).toBe(0);
  });
});

describe("do_errors_typed_zero_writes", () => {
  const cases: { name: string; op: "create" | "approve"; reply: DoWriteResult | Error | { status: 200; data: unknown }; kind: string; code?: string }[] = [
    { name: "401", op: "create", reply: refused(401, "UNAUTHORIZED"), kind: "PROBLEM", code: "UNAUTHORIZED" },
    { name: "404 approve", op: "approve", reply: refused(404, "NOT_FOUND"), kind: "PROBLEM", code: "NOT_FOUND" },
    { name: "409", op: "create", reply: refused(409, "SERIES_CONFLICT", "used"), kind: "PROBLEM", code: "SERIES_CONFLICT" },
    { name: "422", op: "create", reply: refused(422, "BLOCKED_DO", "blocked"), kind: "PROBLEM", code: "BLOCKED_DO" },
    { name: "500", op: "create", reply: refused(500, "INTERNAL"), kind: "PROBLEM", code: "INTERNAL" },
    { name: "503", op: "approve", reply: refused(503, "BUSY"), kind: "PROBLEM", code: "BUSY" },
    { name: "504", op: "create", reply: refused(504, "DEADLINE"), kind: "PROBLEM", code: "DEADLINE" },
    { name: "network", op: "create", reply: new TypeError("Failed to fetch"), kind: "NETWORK" },
    { name: "unexpected body", op: "approve", reply: { status: 200, data: { foo: 1 } }, kind: "UNEXPECTED_RESPONSE" },
  ];

  for (const c of cases) {
    it(`${c.name}: typed ${c.kind}, alert with Retry, no further call, view unchanged, no storage writes`, async () => {
      const typed = await callWrite(() => (c.reply instanceof Error ? Promise.reject(c.reply) : Promise.resolve(c.reply as DoWriteResult)));
      expect(typed.ok).toBe(false);
      if (typed.ok) return;
      expect(typed.error.kind).toBe(c.kind);
      if (c.code) expect(typed.error.kind === "PROBLEM" && typed.error.code).toBe(c.code);

      const reply = c.reply as DoWriteResult | Error;
      const client = mockClient(c.op === "create" ? { create: [reply] } : { approve: [reply] });
      const view = c.op === "create" ? baseView() : { ...baseView(), do_id: 9, do_number: "77" };
      const { container } = renderDo(view, client);
      const checksBefore = container.querySelector("ol.steps")?.outerHTML;
      fireEvent.click(button(c.op === "create" ? "Create DO" : "Approve DO"));
      await screen.findByRole("alert");
      expect(button("Retry")).toBeTruthy();
      expect(screen.queryByText(/^DO \d+ · version/)).toBeNull();
      await new Promise((r) => setTimeout(r, 30));
      expect(totalCalls(client)).toBe(1);
      expect(container.querySelector("ol.steps")?.outerHTML).toBe(checksBefore);
      expect(setItem).toHaveBeenCalledTimes(0);
    });
  }

  it("a download error uses the same alert and leaves the panels alone", async () => {
    const typed = await callFile(() => Promise.resolve({ status: 404, error: problem(404, "NOT_FOUND") } as DocFileResult));
    expect(typed.ok === false && typed.error.kind).toBe("PROBLEM");
    const client = mockClient({ file: [{ status: 404, error: problem(404, "NOT_FOUND") } as DocFileResult, file()] });
    const { container } = renderDo(baseView(), client);
    const before = container.querySelector(".panel")?.outerHTML;
    fireEvent.click(button("Download DO"));
    await screen.findByRole("alert");
    expect(container.querySelector(".panel")?.outerHTML).toBe(before);
    expect(button("Create DO").disabled).toBe(false);
    fireEvent.click(button("Retry"));
    await waitFor(() => expect(client.getDocFile).toHaveBeenCalledTimes(2));
    expect(client.getDocFile.mock.calls[1][0].path).toEqual({ id: 70, n: 2 });
    expect(setItem).toHaveBeenCalledTimes(0);
  });

  it("a view that fails parseDoView shows the error state and no panels", () => {
    const { client, container } = renderDo({ ...baseView(), checks: [] });
    expect(screen.getByRole("alert").textContent).toContain("cannot be shown");
    expect(container.querySelector(".steps")).toBeNull();
    expect(screen.queryByRole("button", { name: "Create DO" })).toBeNull();
    expect(totalCalls(client)).toBe(0);
    expect(setItem).toHaveBeenCalledTimes(0);
  });

  it("shows loading while a call is in flight", () => {
    const client = mockClient({ create: ["never"] });
    renderDo(baseView(), client);
    fireEvent.click(button("Create DO"));
    expect(screen.getByText("Working…")).toBeTruthy();
    expect(button("Create DO").disabled).toBe(true);
  });
});

describe("parseDoView", () => {
  const sevenChecks = { ...baseView(), checks: CHECK_IDS.slice(0, 7).map((id) => ({ id, pass: true })) };
  const dupPart = { ...baseView(), pack: [...(baseView().pack as unknown[]).slice(0, 3), { part: "DO", present: true }] };
  const voidState = { ...baseView(), versions: [ver(1, "77", "VOID", SHA_A)] };
  const shortSha = { ...baseView(), versions: [ver(1, "77", "ISSUED", SHA_A.slice(0, 63))] };
  const inputs: [string, unknown][] = [
    ["null", null],
    ["{}", {}],
    ["seven checks", sevenChecks],
    ["duplicate pack part", dupPart],
    ["VOID state", voidState],
    ["63-char sha256", shortSha],
    ["no trades", { ...baseView(), trades: [] }],
    ["float id", { ...baseView(), vault_id: 1.5 }],
  ];
  for (const [name, input] of inputs) {
    it(`returns VIEW_SHAPE for ${name}`, () => {
      const result = parseDoView(input);
      expect(result.ok).toBe(false);
      if (!result.ok) expect(result.error.kind).toBe("VIEW_SHAPE");
    });
  }

  it("parses the base view and keeps digit-string ids", () => {
    const result = parseDoView({ ...baseView(), do_id: "9007199254740993", invoice_no: "" });
    expect(result.ok).toBe(true);
    if (!result.ok) return;
    expect(result.view.do_id).toBe("9007199254740993");
    expect(result.view.invoice_no).toBeNull();
    expect(result.view.checks.map((c) => c.id)).toEqual([...CHECK_IDS]);
  });
});

describe("CR-107", () => {
  const MISMATCH_TEXT = "Invoice amount differs by ₹1.01";
  const RATE_TEXT = "Amount not checked: rate missing";

  function expectNoWarning() {
    expect(screen.queryByText(MISMATCH_TEXT)).toBeNull();
    expect(screen.queryByText(RATE_TEXT)).toBeNull();
    expect(screen.queryByText(/Invoice amount differs by/)).toBeNull();
  }

  function expectNotBlocked() {
    expect(screen.getByText("Ready").className).toBe("badge");
    expect(screen.queryByText("Blocked")).toBeNull();
    expect(screen.queryByText("DO blocked")).toBeNull();
    expect(button("Approve DO").disabled).toBe(false);
  }

  for (const [label, warning, text] of [
    ["invoice_amount_mismatch", MISMATCH, MISMATCH_TEXT],
    ["rate_missing", RATE_MISSING, RATE_TEXT],
  ] as const) {
    it(`shows ${label} from the create answer, in a notice, without blocking`, async () => {
      const client = mockClient({ create: [saved(55, 1, 201, warning)] });
      renderDo(baseView(), client);
      expect(button("Create DO").disabled).toBe(false);
      fireEvent.click(button("Create DO"));
      const notice = await screen.findByText(text);
      expect(notice.className).toBe("notice");
      expect(notice.getAttribute("role")).toBe("status");
      expect(notice.closest(".panel")?.querySelector("h2")).toBeTruthy();
      expectNotBlocked();
    });

    it(`shows ${label} from a view with do_id set straight after mount (reload or view)`, () => {
      renderDo({ ...baseView(), do_id: 9, do_number: "77", warning });
      expect(screen.getByText(text)).toBeTruthy();
      expectNotBlocked();
    });

    it(`keeps Create enabled with ${label} on a view without a DO yet`, () => {
      renderDo({ ...baseView(), warning });
      expect(screen.getByText(text)).toBeTruthy();
      expect(screen.getByText("Ready").className).toBe("badge");
      expect(button("Create DO").disabled).toBe(false);
    });
  }

  it("shows neither string after a 201 with no warning", async () => {
    const client = mockClient({ create: [saved(55, 1)] });
    renderDo(baseView(), client);
    fireEvent.click(button("Create DO"));
    await screen.findByText("DO 55 · version 1");
    expectNoWarning();
  });

  it("shows the create answer's warning, not the view's, after a create", async () => {
    const client = mockClient({ create: [saved(55, 1)] });
    renderDo({ ...baseView(), warning: RATE_MISSING }, client);
    expect(screen.getByText(RATE_TEXT)).toBeTruthy();
    fireEvent.click(button("Create DO"));
    await screen.findByText("DO 55 · version 1");
    expectNoWarning();
  });

  it("shows neither string for a view with warning absent or null", () => {
    const { unmount } = renderDo({ ...baseView(), do_id: 9, do_number: "77" });
    expectNoWarning();
    unmount();
    renderDo({ ...baseView(), do_id: 9, do_number: "77", warning: null });
    expectNoWarning();
  });

  it("formats the difference with BigInt in the app rupee format", () => {
    renderDo({ ...baseView(), do_id: 9, warning: { ...MISMATCH, invoice_net_paise: "270045000", allotted_paise: "270295000" } });
    expect(screen.getByText("Invoice amount differs by ₹2,500")).toBeTruthy();
  });

  it("parseDoView keeps a valid warning and returns VIEW_SHAPE for a malformed one", () => {
    const ok = parseDoView({ ...baseView(), warning: RATE_MISSING });
    expect(ok.ok && ok.view.warning).toEqual({ name: "rate_missing", invoice_net_paise: "270045101" });
    const bad: [string, unknown][] = [
      ["unknown name", { ...MISMATCH, name: "amount_off" }],
      ["invoice_amount_mismatch without allotted_paise", { name: "invoice_amount_mismatch", invoice_net_paise: 270045101 }],
      ["float paise", { ...RATE_MISSING, invoice_net_paise: 1.5 }],
      ["not an object", "rate_missing"],
    ];
    for (const [name, warning] of bad) {
      const result = parseDoView({ ...baseView(), warning });
      expect(result.ok, name).toBe(false);
      if (!result.ok) expect(result.error.kind, name).toBe("VIEW_SHAPE");
    }
  });

  it("callWrite reads the warning and treats a malformed one as UNEXPECTED_RESPONSE", async () => {
    const good = await callWrite(() => Promise.resolve(saved(55, 1, 201, MISMATCH)));
    expect(good).toEqual({
      ok: true,
      value: { kind: "SAVED", id: 55, version: 1, warning: { ...MISMATCH, invoice_net_paise: "270045101", allotted_paise: "270045000" } },
    });
    const none = await callWrite(() => Promise.resolve(saved(55, 1)));
    expect(none).toEqual({ ok: true, value: { kind: "SAVED", id: 55, version: 1, warning: null } });
    const bad = await callWrite(() => Promise.resolve(saved(55, 1, 201, { name: "invoice_amount_mismatch", invoice_net_paise: 1 })));
    expect(bad).toEqual({ ok: false, error: { kind: "UNEXPECTED_RESPONSE" } });
  });
});

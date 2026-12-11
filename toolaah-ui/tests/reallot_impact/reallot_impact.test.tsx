import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Problem, TradePatch } from "../../src/api/gen";
import fixture from "../../../contracts/fixtures/endpoints/previewAllotmentImpact/response.json";
import ReallotImpactPanelDefault, {
  ReallotImpactPanel,
} from "../../src/screens/reallot_impact/ReallotImpactPanel";
import {
  callPreview,
  type ImpactClient,
  type PreviewAllotmentImpactQuery,
  type PreviewAllotmentImpactResponse,
} from "../../src/screens/reallot_impact/call";
import { parseImpact } from "../../src/screens/reallot_impact/parse";

type Deferred = {
  promise: Promise<PreviewAllotmentImpactResponse>;
  resolve: (r: PreviewAllotmentImpactResponse) => void;
  reject: (e: unknown) => void;
};

function deferred(): Deferred {
  let resolve!: Deferred["resolve"];
  let reject!: Deferred["reject"];
  const promise = new Promise<PreviewAllotmentImpactResponse>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function mockClient(
  impl: (q: PreviewAllotmentImpactQuery) => Promise<PreviewAllotmentImpactResponse>,
) {
  const previewAllotmentImpact = vi.fn(impl);
  const client: ImpactClient = { previewAllotmentImpact };
  return { client, previewAllotmentImpact };
}

function problem(status: number, code: Problem["code"], code_num: number): Problem {
  return {
    type: `urn:toolaah:err:${code}`,
    title: code,
    status,
    code,
    code_num,
    detail: `${code} detail`,
    trace_id: `trace-${status}`,
  };
}

const flush = () => act(async () => {});

const confirmButton = () => screen.getByRole("button", { name: "Confirm" }) as HTMLButtonElement;

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("reallot_impact", () => {
  it("AT-FR-22-a", async () => {
    const body = {
      trade_id: 101,
      changes: [
        {
          bar_serial: "004671",
          from_trade_id: 101,
          to_trade_id: 205,
          qty: { value: "300000", unit_code: "KG" },
          effect: "moved",
        },
        { bar_id: 9 },
      ],
    };
    const { client } = mockClient(async () => ({ status: 200, body }));
    const onConfirm = vi.fn();
    const { container } = render(
      <ReallotImpactPanel
        tradeId={101}
        patch={{ promised_date: "2026-12-01" }}
        client={client}
        onConfirm={onConfirm}
        onCancel={() => {}}
      />,
    );
    await flush();

    expect(screen.getByRole("heading", { name: "Re-allot impact" })).toBeTruthy();
    const rows = container.querySelectorAll(".row");
    expect(rows.length).toBe(2);
    for (const text of ["004671", "101", "205", "300000", "KG", "moved"]) {
      expect(rows[0].textContent).toContain(text);
    }
    expect(rows[1].textContent).toContain("9");
    expect(within(rows[1] as HTMLElement).getAllByText("—").length).toBe(4);

    expect(confirmButton().disabled).toBe(false);
    expect(onConfirm).toHaveBeenCalledTimes(0);
    fireEvent.click(confirmButton());
    expect(onConfirm).toHaveBeenCalledTimes(1);

    cleanup();
    const empty = mockClient(async () => ({ status: 200, body: fixture }));
    const onCancel = vi.fn();
    const second = render(
      <ReallotImpactPanelDefault
        tradeId={101}
        patch={{ promised_date: "2026-12-01" }}
        client={empty.client}
        onConfirm={() => {}}
        onCancel={onCancel}
      />,
    );
    await flush();
    const emptyEl = second.container.querySelector(".empty");
    expect(emptyEl?.textContent).toBe("No allotment changes");
    expect(second.container.querySelectorAll(".row").length).toBe(0);
    expect(confirmButton().disabled).toBe(false);
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(onCancel).toHaveBeenCalledTimes(1);
  });

  it("reallot_impact_implements_port_against_mock", async () => {
    const calls: Deferred[] = [];
    const { client, previewAllotmentImpact } = mockClient(() => {
      const d = deferred();
      calls.push(d);
      return d.promise;
    });
    const patch: TradePatch = { promised_date: "2026-12-01" };
    const props = { client, onConfirm: vi.fn(), onCancel: vi.fn() };
    const { container, rerender, unmount } = render(
      <ReallotImpactPanel tradeId={101} patch={patch} {...props} />,
    );
    await flush();

    expect(previewAllotmentImpact).toHaveBeenCalledTimes(1);
    const [query, ...rest] = previewAllotmentImpact.mock.calls[0];
    expect(rest).toEqual([]);
    expect(Object.keys(query).sort()).toEqual(["patch", "trade_id"]);
    expect(query.trade_id).toBe(101);
    expect(JSON.parse(query.patch)).toEqual(patch);
    expect(screen.getByRole("status")).toBeTruthy();
    expect(confirmButton().disabled).toBe(true);

    rerender(<ReallotImpactPanel tradeId={101} patch={{ promised_date: "2026-12-01" }} {...props} />);
    await flush();
    expect(previewAllotmentImpact).toHaveBeenCalledTimes(1);

    const changed: TradePatch = { promised_date: "2026-12-05" };
    rerender(<ReallotImpactPanel tradeId={101} patch={changed} {...props} />);
    await flush();
    expect(previewAllotmentImpact).toHaveBeenCalledTimes(2);
    expect(JSON.parse(previewAllotmentImpact.mock.calls[1][0].patch)).toEqual(changed);

    // Second answer first, then the stale first answer: only the second is shown.
    await act(async () => {
      calls[1].resolve({ status: 200, body: { trade_id: 101, changes: [] } });
    });
    await act(async () => {
      calls[0].resolve({ status: 200, body: { trade_id: 101, changes: [{ bar_serial: "STALE" }] } });
    });
    expect(container.querySelectorAll(".row").length).toBe(0);
    expect(container.textContent).not.toContain("STALE");
    expect(container.querySelector(".empty")?.textContent).toBe("No allotment changes");
    expect(confirmButton().disabled).toBe(false);

    // Props change: confirm is disabled at once, before the new answer.
    rerender(<ReallotImpactPanel tradeId={102} patch={changed} {...props} />);
    expect(confirmButton().disabled).toBe(true);
    await flush();
    expect(previewAllotmentImpact).toHaveBeenCalledTimes(3);
    expect(previewAllotmentImpact.mock.calls[2][0].trade_id).toBe(102);

    // Unmount before resolve: no warning, no state change.
    const errorSpy = vi.spyOn(console, "error");
    unmount();
    await act(async () => {
      calls[2].resolve({ status: 200, body: { trade_id: 102, changes: [] } });
    });
    expect(errorSpy).not.toHaveBeenCalled();
    expect(previewAllotmentImpact).toHaveBeenCalledTimes(3);
    expect(props.onConfirm).not.toHaveBeenCalled();
  });

  describe("reallot_impact_errors_typed_zero_writes", () => {
    const cases: {
      name: string;
      answer: () => Promise<PreviewAllotmentImpactResponse>;
      kind: string;
      code?: string;
      message?: RegExp;
    }[] = [
      { name: "401", answer: async () => ({ status: 401, body: problem(401, "UNAUTHORIZED", 1004) }), kind: "PROBLEM", code: "UNAUTHORIZED" },
      { name: "404", answer: async () => ({ status: 404, body: problem(404, "NOT_FOUND", 1003) }), kind: "PROBLEM", code: "NOT_FOUND", message: /trade not found/i },
      { name: "500", answer: async () => ({ status: 500, body: problem(500, "INTERNAL", 9999) }), kind: "PROBLEM", code: "INTERNAL" },
      { name: "503 BUSY", answer: async () => ({ status: 503, body: problem(503, "BUSY", 3004) }), kind: "PROBLEM", code: "BUSY" },
      { name: "504 DEADLINE", answer: async () => ({ status: 504, body: problem(504, "DEADLINE", 3002) }), kind: "PROBLEM", code: "DEADLINE" },
      { name: "rejected", answer: () => Promise.reject(new Error("offline")), kind: "NETWORK" },
      { name: "trade_id mismatch", answer: async () => ({ status: 200, body: { trade_id: 999, changes: [] } }), kind: "IMPACT_SHAPE" },
      { name: "bad row", answer: async () => ({ status: 200, body: { trade_id: 101, changes: [{ qty: 5 }] } }), kind: "IMPACT_SHAPE" },
    ];

    for (const c of cases) {
      it(`reallot_impact_errors_typed_zero_writes ${c.name}`, async () => {
        const setItem = vi.spyOn(Storage.prototype, "setItem");
        const patch: TradePatch = { promised_date: "2026-12-01" };

        const wrapped = await callPreview(mockClient(c.answer).client, 101, patch);
        expect(wrapped.ok).toBe(false);
        if (!wrapped.ok) {
          expect(wrapped.error.kind).toBe(c.kind);
          if (c.code) {
            expect(wrapped.error.kind === "PROBLEM" && wrapped.error.code).toBe(c.code);
            expect(wrapped.error.kind === "PROBLEM" && wrapped.error.trace_id).toMatch(/^trace-/);
          }
        }

        const { client, previewAllotmentImpact } = mockClient(c.answer);
        const onConfirm = vi.fn();
        const { container } = render(
          <ReallotImpactPanel tradeId={101} patch={patch} client={client} onConfirm={onConfirm} onCancel={() => {}} />,
        );
        await flush();

        const notice = container.querySelector(".notice");
        expect(notice).toBeTruthy();
        if (c.message) expect(notice?.textContent).toMatch(c.message);
        expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
        expect(confirmButton().disabled).toBe(true);
        expect(container.querySelectorAll(".row").length).toBe(0);
        expect(container.querySelector(".empty")).toBeNull();

        await flush();
        expect(previewAllotmentImpact).toHaveBeenCalledTimes(1);

        fireEvent.click(screen.getByRole("button", { name: "Retry" }));
        await flush();
        expect(previewAllotmentImpact).toHaveBeenCalledTimes(2);
        expect(previewAllotmentImpact.mock.calls[1][0].trade_id).toBe(101);
        fireEvent.click(confirmButton());
        expect(onConfirm).not.toHaveBeenCalled();
        expect(setItem).toHaveBeenCalledTimes(0);
      });
    }

    it("reallot_impact_errors_typed_zero_writes unlisted status and non-problem body", async () => {
      const teapot = await callPreview(mockClient(async () => ({ status: 418, body: {} })).client, 101, {});
      expect(!teapot.ok && teapot.error.kind).toBe("UNEXPECTED_RESPONSE");
      const plain = await callPreview(mockClient(async () => ({ status: 500, body: "oops" })).client, 101, {});
      expect(!plain.ok && plain.error.kind).toBe("UNEXPECTED_RESPONSE");
      const none = await callPreview(
        mockClient(async () => undefined as unknown as PreviewAllotmentImpactResponse).client,
        101,
        {},
      );
      expect(!none.ok && none.error.kind).toBe("NETWORK");
    });
  });

  describe("reallot_impact parser", () => {
    it("parses the contract fixture", () => {
      const r = parseImpact(fixture, 101);
      expect(r.ok).toBe(true);
      expect(r.ok && r.changes).toEqual([]);
    });

    it("accepts a digit-string trade_id and ignores unknown row fields", () => {
      const r = parseImpact({ trade_id: "101", changes: [{ bar_id: "7", extra: { x: 1 } }] }, 101);
      expect(r.ok).toBe(true);
      expect(r.ok && r.changes).toEqual([{ bar_id: "7" }]);
    });

    it("returns IMPACT_SHAPE without throwing for bad bodies", () => {
      const bad: unknown[] = [
        null,
        {},
        { trade_id: 101 },
        { trade_id: 101, changes: {} },
        { trade_id: 101, changes: [{}] },
        { trade_id: 101, changes: [{ bar_id: 1.5 }] },
        { trade_id: 101, changes: [{ bar_serial: 4 }] },
        { trade_id: 101, changes: [{ bar_id: 1, effect: 3 }] },
        { trade_id: 101, changes: [{ bar_id: 1, qty: { value: 5, unit_code: "KG" } }] },
        "x",
        [],
      ];
      for (const body of bad) {
        const r = parseImpact(body, 101);
        expect(r.ok).toBe(false);
        expect(!r.ok && r.error.kind).toBe("IMPACT_SHAPE");
      }
    });
  });
});

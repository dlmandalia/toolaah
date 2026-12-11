import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { PendingDeliveryReport, parseSnapshot } from "../../src/screens/pending_delivery";
import { PARTY_A, PARTY_B, PRD, commodity, g617, grand, mockRead, ok, problem, qe4, row } from "./fixtures";

// The factory host is shared by many jobs; under load a render can stall past vitest's 5 s default.
vi.setConfig({ testTimeout: 30_000 });

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function parties(container: HTMLElement): HTMLElement[] {
  return Array.from(container.querySelectorAll<HTMLElement>('[data-section="party"]'));
}

function rowKinds(el: Element): string[] {
  return Array.from(el.querySelectorAll<HTMLElement>("[data-row]")).map((r) => r.dataset.row ?? "");
}

async function renderReport(body: unknown) {
  const read = mockRead(ok(body));
  const view = render(<PendingDeliveryReport read={read} />);
  await waitFor(() => expect(view.container.querySelector('[data-section="grand"]')).not.toBeNull());
  return { ...view, read };
}

describe("pending_delivery PRD v0.55 fixture", () => {
  it("shows A sell 100 − 35 = 65, its dated rows, then a separate No date row of 5 last", async () => {
    const { container } = await renderReport(PRD);
    const sell = container.querySelector('[data-party-id="1"] [data-side="sell"] [data-commodity-id="3"]')!;
    expect(sell).not.toBeNull();
    expect(rowKinds(sell)).toEqual(["working", "date", "date", "no-date"]);

    const rows = Array.from(sell.querySelectorAll<HTMLElement>("[data-row]"));
    const [working, d1, d2, noDate] = rows;
    expect(working.textContent).toContain("100.0000kg");
    expect(working.textContent).toContain("35.0000kg");
    expect(working.textContent).toContain("65.0000kg");
    expect(working.textContent).toBe("Silver100.0000kg − 35.0000kg = 65.0000kg");
    expect(d1.dataset.date).toBe("2026-12-05");
    expect(d1.textContent).toContain("40.0000kg");
    expect(d2.dataset.date).toBe("2026-12-08");
    expect(noDate.textContent).toBe("No date5.0000kg");
    expect(noDate).not.toBe(working);
    expect(working.contains(noDate)).toBe(false);
    expect(noDate.contains(working)).toBe(false);
    expect(rows.at(-1)).toBe(noDate);
  });

  it("leaves out a No date row whose pending is 0", async () => {
    const { container } = await renderReport(PRD);
    const b = container.querySelector('[data-party-id="2"]')!;
    expect(rowKinds(b)).toEqual(["working", "date"]);
    expect(b.querySelector('[data-row="no-date"]')).toBeNull();
    expect(b.textContent).not.toContain("No date");
  });

  it("keeps A buy (30) and sell (65) as separate sections, buy first, never netted", async () => {
    const { container } = await renderReport(PRD);
    const a = container.querySelector('[data-party-id="1"]')!;
    const sides = Array.from(a.querySelectorAll<HTMLElement>("[data-side]"));
    expect(sides.map((s) => s.dataset.side)).toEqual(["buy", "sell"]);
    const [buy, sell] = sides;
    expect(buy.contains(sell) || sell.contains(buy)).toBe(false);
    expect(buy.querySelector('[data-row="working"]')!.textContent).toContain("= 30.0000kg");
    expect(sell.querySelector('[data-row="working"]')!.textContent).toContain("= 65.0000kg");
    for (const el of Array.from(container.querySelectorAll("[data-row]"))) {
      expect(el.textContent).not.toContain("= 35.0000kg");
    }
    // B has no buy commodities, so no buy section.
    expect(container.querySelector('[data-party-id="2"] [data-side="buy"]')).toBeNull();
  });

  it("flags a row with incomplete_qty > 0 as INCOMPLETE with that quantity, and no other row", async () => {
    const { container } = await renderReport(PRD);
    const flagged = container.querySelector('[data-party-id="1"] [data-side="sell"] [data-date="2026-12-08"]')!;
    expect(flagged.textContent).toContain("INCOMPLETE");
    expect(flagged.querySelector(".badge.amber")!.textContent).toBe("INCOMPLETE 10.0000kg");
    const clean = container.querySelector('[data-party-id="1"] [data-side="sell"] [data-date="2026-12-05"]')!;
    expect(clean.textContent).not.toContain("INCOMPLETE");
    expect(clean.querySelector(".badge")).toBeNull();
    expect(container.querySelectorAll(".badge.amber")).toHaveLength(1);
  });
});

describe("pending_delivery dashboard all parties", () => {
  it("renders three parties in the given order, then grand totals per side, one line per commodity/unit", async () => {
    const third = {
      party_id: 9,
      party_name: "C Bullion",
      buy: [commodity(4, "Gold", "g", [200, 0, 200], [row("2026-12-02", 200, 0, "g")])],
      sell: [],
    };
    const snapshot = {
      parties: [PARTY_B, third, PARTY_A],
      grand_totals: {
        buy: [grand(3, "Silver", "kg", [30, 0, 30]), grand(4, "Gold", "g", [200, 0, 200])],
        sell: [grand(3, "Silver", "kg", [150, 45, 105])],
      },
    };
    const { container } = await renderReport(snapshot);
    expect(parties(container).map((p) => p.dataset.partyId)).toEqual(["2", "9", "1"]);
    expect(parties(container).map((p) => p.querySelector("h2")!.textContent)).toEqual([
      "B Metals",
      "C Bullion",
      "A Traders",
    ]);

    const grandSection = container.querySelector('[data-section="grand"]')!;
    const last = parties(container).at(-1)!;
    expect(last.compareDocumentPosition(grandSection) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();

    const buyLines = Array.from(grandSection.querySelectorAll<HTMLElement>('[data-side="buy"] [data-row="grand"]'));
    expect(buyLines.map((l) => l.dataset.commodityId)).toEqual(["3", "4"]);
    expect(buyLines[0].textContent).toBe("Silver30.0000kg − 0.0000kg = 30.0000kg");
    expect(buyLines[1].textContent).toBe("Gold200.0000g − 0.0000g = 200.0000g");
    const sellLines = grandSection.querySelectorAll('[data-side="sell"] [data-row="grand"]');
    expect(sellLines).toHaveLength(1);
    // Nothing is summed across commodities or units: 30 kg + 200 g is never shown as one figure.
    expect(grandSection.textContent).not.toContain("230");
  });

  it("has no input, select or date/range/party control", async () => {
    const { container } = await renderReport(PRD);
    expect(container.querySelectorAll("input, select").length).toBe(0);
    expect(container.querySelectorAll("textarea, form, [type=date], [role=combobox]").length).toBe(0);
    expect(screen.queryByLabelText(/date|range|as of|party/i)).toBeNull();
    // The only button the screen ever shows is Retry, and only in an error state.
    expect(container.querySelectorAll("button").length).toBe(0);
  });

  it("calls the read port once on mount with zero arguments", async () => {
    const { read } = await renderReport(PRD);
    expect(read).toHaveBeenCalledTimes(1);
    expect(read).toHaveBeenCalledWith();
    expect(read.mock.calls[0]).toHaveLength(0);
  });

  it("shows a nothing-pending message for an empty snapshot", async () => {
    const read = mockRead(ok({ parties: [], grand_totals: { buy: [], sell: [] } }));
    const { container } = render(<PendingDeliveryReport read={read} />);
    expect(await screen.findByText("Nothing is pending delivery.")).toBeTruthy();
    expect(parties(container)).toHaveLength(0);
  });
});

describe("pending_delivery error states", () => {
  it("3007 shows a retry message and no report; Retry calls the port again and renders it", async () => {
    const read = mockRead(problem(503, 3007), ok(PRD));
    const { container } = render(<PendingDeliveryReport read={read} />);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("busy");
    expect(parties(container)).toHaveLength(0);
    expect(container.querySelector('[data-section="grand"]')).toBeNull();
    expect(container.querySelector("[data-row]")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(parties(container)).toHaveLength(2));
    expect(read).toHaveBeenCalledTimes(2);
    expect(read.mock.calls[1]).toHaveLength(0);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it.each([
    [400, 2026, "no date or party options"],
    [403, 2027, "not allowed"],
  ])("%i with code %i shows a plain message and no report", async (status, code, text) => {
    const read = mockRead(problem(status, code));
    const { container } = render(<PendingDeliveryReport read={read} />);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain(text);
    expect(parties(container)).toHaveLength(0);
    expect(container.querySelector("[data-row]")).toBeNull();
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
  });

  it("falls back to the HTTP status when the Problem has no code_num", async () => {
    const read = mockRead({ status: 503, body: { title: "busy" } });
    render(<PendingDeliveryReport read={read} />);
    expect((await screen.findByRole("alert")).textContent).toContain("HTTP 503");
  });

  it.each([
    ["an unknown status", { status: 500, body: null }],
    ["a network rejection", new Error("offline")],
    ["a body that does not parse", { status: 200, body: { parties: [{ party_id: 1 }] } }],
  ])("shows a generic error with Retry for %s", async (_name, answer) => {
    const read = mockRead(answer, ok(PRD));
    const { container } = render(<PendingDeliveryReport read={read} />);
    await screen.findByRole("alert");
    expect(parties(container)).toHaveLength(0);
    expect(container.querySelector("[data-row]")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(parties(container)).toHaveLength(2));
    expect(read).toHaveBeenCalledTimes(2);
  });
});

describe("pending_delivery parseSnapshot", () => {
  it("accepts the PRD fixture and rejects partial or float bodies", () => {
    expect(parseSnapshot(PRD).ok).toBe(true);
    const floaty = structuredClone(PRD);
    floaty.parties[0].sell[0].pending = { value: "65.5", unit_code: "kg" };
    expect(parseSnapshot(floaty).ok).toBe(false);
    const noName = structuredClone(PRD) as { parties: { party_name?: string }[] };
    delete noName.parties[1].party_name;
    expect(parseSnapshot(noName).ok).toBe(false);
    const badDate = structuredClone(PRD);
    (badDate.parties[0].sell[0].rows[1] as { promised_date: string | null }).promised_date = "05/12/2026";
    expect(parseSnapshot(badDate).ok).toBe(false);
    expect(parseSnapshot({ parties: [] }).ok).toBe(false);
    expect(parseSnapshot(null).ok).toBe(false);
  });
});

/** CR-066: the v061 working line `booked − delivered − netted = pending`, netted shown only if > 0. */
describe("pending_delivery netted term (CR-066)", () => {
  /** One party selling the given Silver line, with the given grand sell line. */
  function nettedSnapshot(line: object, grandLine: object = line) {
    return {
      parties: [
        {
          party_id: 1,
          party_name: "A Traders",
          buy: [],
          sell: [{ ...line, rows: [{ promised_date: "2026-12-05", pending: qe4("2000"), incomplete_qty: qe4("0") }] }],
        },
      ],
      grand_totals: { buy: [], sell: [grandLine] },
    };
  }

  async function expectRejected(body: unknown) {
    expect(parseSnapshot(body).ok).toBe(false);
    const read = mockRead(ok(body));
    const { container } = render(<PendingDeliveryReport read={read} />);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("The server sent a report this screen cannot read.");
    expect(parties(container)).toHaveLength(0);
    expect(container.querySelector("[data-row]")).toBeNull();
    expect(container.textContent).not.toContain("−0.1000kg");
  }

  it("G-61-7: renders 10 − 9.7 − 0.1 = 0.2 on the working line and the grand line", async () => {
    const { container } = await renderReport(nettedSnapshot(g617()));
    const working = container.querySelector('[data-party-id="1"] [data-side="sell"] [data-row="working"]')!;
    expect(working.textContent).toBe("Silver10.0000kg − 9.7000kg − 0.1000kg = 0.2000kg");
    const grandLine = container.querySelector('[data-section="grand"] [data-side="sell"] [data-row="grand"]')!;
    expect(grandLine.textContent).toBe("Silver10.0000kg − 9.7000kg − 0.1000kg = 0.2000kg");
  });

  it("hides netted at 0 and when the key is missing: the three-term line exactly as today", async () => {
    for (const netted of [0, undefined]) {
      const line = commodity(3, "Silver", "kg", [100, 35, 65], [row("2026-12-05", 65)], netted);
      const grandLine = grand(3, "Silver", "kg", [100, 35, 65], netted);
      expect(Object.hasOwn(line, "netted")).toBe(netted !== undefined);
      const view = await renderReport({
        parties: [{ party_id: 1, party_name: "A Traders", buy: [], sell: [line] }],
        grand_totals: { buy: [], sell: [grandLine] },
      });
      const working = view.container.querySelector('[data-row="working"]')!;
      expect(working.textContent).toBe("Silver100.0000kg − 35.0000kg = 65.0000kg");
      expect(view.container.querySelector('[data-row="grand"]')!.textContent).toBe(
        "Silver100.0000kg − 35.0000kg = 65.0000kg",
      );
      view.unmount();
    }
  });

  it("rejects a negative netted with the parse error and no report", async () => {
    await expectRejected(nettedSnapshot(g617({ netted: "-1000" }), g617()));
    await expectRejected(nettedSnapshot(g617(), g617({ netted: "-1000" })));
  });

  it("rejects a netted line whose booked − delivered − netted is not pending", async () => {
    await expectRejected(nettedSnapshot(g617({ pending: "3000" }), g617()));
    await expectRejected(nettedSnapshot(g617(), g617({ pending: "3000" })));
  });

  it("rejects a netted that is not a scaled integer", () => {
    expect(parseSnapshot(nettedSnapshot(g617({ netted: "0.1" }))).ok).toBe(false);
  });

  it("leaves buy and gold lines (netted 0) unchanged beside a netted sell line", async () => {
    const snapshot = {
      parties: [
        {
          party_id: 1,
          party_name: "A Traders",
          buy: [
            commodity(3, "Silver", "kg", [30, 0, 30], [row("2026-12-10", 30)], 0),
            commodity(4, "Gold", "g", [200, 0, 200], [row("2026-12-02", 200, 0, "g")], 0),
          ],
          sell: [{ ...g617(), rows: [] }],
        },
      ],
      grand_totals: {
        buy: [grand(3, "Silver", "kg", [30, 0, 30], 0), grand(4, "Gold", "g", [200, 0, 200], 0)],
        sell: [g617()],
      },
    };
    const { container } = await renderReport(snapshot);
    const buy = Array.from(container.querySelectorAll('[data-party-id="1"] [data-side="buy"] [data-row="working"]'));
    expect(buy.map((l) => l.textContent)).toEqual([
      "Silver30.0000kg − 0.0000kg = 30.0000kg",
      "Gold200.0000g − 0.0000g = 200.0000g",
    ]);
    const sell = container.querySelector('[data-party-id="1"] [data-side="sell"] [data-row="working"]')!;
    expect(sell.textContent).toBe("Silver10.0000kg − 9.7000kg − 0.1000kg = 0.2000kg");
    const grandBuy = Array.from(
      container.querySelectorAll('[data-section="grand"] [data-side="buy"] [data-row="grand"]'),
    );
    expect(grandBuy.map((l) => l.textContent)).toEqual([
      "Silver30.0000kg − 0.0000kg = 30.0000kg",
      "Gold200.0000g − 0.0000g = 200.0000g",
    ]);
  });
});

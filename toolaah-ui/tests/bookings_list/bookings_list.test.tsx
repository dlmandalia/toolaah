import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import fixture from "../../../contracts/fixtures/endpoints/getPending/response.json";
import { BookingsList, fetchPage } from "../../src/screens/bookings_list";
import { WRITE_OPS, complete, field, mockClient, page, problem, rows } from "./helpers";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("AT-FR-7-a", () => {
  it("marks rows missing counterparty or price INCOMPLETE, first, with — for missing cells", async () => {
    const noCounterparty = {
      id: 2,
      ref: "BK-2",
      side: "buy",
      pricing_type: "FIXED_MCX",
      commodity_id: 3,
      qty: { value: "300000", unit_code: "kg" },
      mcx_paise: "9400000",
      premium_paise: "60000",
    };
    const noPrice = {
      id: 3,
      ref: "BK-3",
      side: "buy",
      pricing_type: "OUTRIGHT",
      counterparty_id: 14,
      commodity_id: 3,
      qty: { value: "300000", unit_code: "kg" },
    };
    const client = mockClient([page([])], [page([complete, noCounterparty, noPrice])]);
    const { container } = render(<BookingsList client={client} />);
    await waitFor(() => expect(rows(container)).toHaveLength(3));

    const [first, second, third] = rows(container);
    expect(first.dataset.bookingId).toBe("2");
    expect(first.dataset.state).toBe("INCOMPLETE");
    expect(first.textContent).toContain("INCOMPLETE");
    expect(field(first, "reason")).toBe("Counterparty missing");
    expect(field(first, "counterparty")).toBe("—");

    expect(second.dataset.bookingId).toBe("3");
    expect(second.dataset.state).toBe("INCOMPLETE");
    expect(field(second, "reason")).toBe("Price missing");

    expect(third.dataset.bookingId).toBe("1");
    expect(third.dataset.state).not.toBe("INCOMPLETE");
    expect(third.textContent).not.toContain("INCOMPLETE");
    expect(third.querySelector(".badge.amber")).toBeNull();
    expect(third.querySelector(".badge")?.textContent).toBe("Complete");

    for (const row of rows(container)) {
      for (const bad of ["undefined", "null", "NaN"]) expect(row.textContent).not.toContain(bad);
      for (const el of Array.from(row.querySelectorAll("[data-field]"))) {
        expect(el.textContent).not.toBe("");
        expect(el.textContent).not.toBe("0");
      }
    }
  });
});

describe("AT-FR-68-a", () => {
  it("shows MCX without premium as INCOMPLETE awaiting premium with — for allotment, DO and net", async () => {
    const awaiting = {
      id: 7,
      ref: "BK-7",
      side: "sell",
      pricing_type: "FIXED_MCX",
      counterparty_id: 12,
      commodity_id: 3,
      qty: { value: "300000", unit_code: "kg" },
      mcx_paise: "9400000",
      allotment: "STRAY-ALLOT-777",
      do_number: "STRAY-DO-888",
      net_paise: "123456789",
    };
    const client = mockClient([page([awaiting])], [page([])]);
    const { container } = render(<BookingsList client={client} />);
    await waitFor(() => expect(rows(container)).toHaveLength(1));

    const [row] = rows(container);
    expect(row.dataset.state).toBe("INCOMPLETE");
    expect(row.querySelector(".badge.amber")?.textContent).toBe("INCOMPLETE");
    expect(field(row, "reason")).toBe("Awaiting premium");
    expect(field(row, "allotment")).toBe("—");
    expect(field(row, "do")).toBe("—");
    expect(field(row, "net")).toBe("—");
    const html = container.innerHTML;
    for (const stray of ["STRAY-ALLOT-777", "STRAY-DO-888", "123456789", "12,34,567.89"]) {
      expect(html).not.toContain(stray);
    }
  });

  it("shows allotment, DO and net for a complete row that carries them", async () => {
    const withValues = { ...complete, allotment: "AL-1", do_number: "DO-9", net_paise: "123456789" };
    const client = mockClient([page([])], [page([withValues])]);
    const { container } = render(<BookingsList client={client} />);
    await waitFor(() => expect(rows(container)).toHaveLength(1));
    const [row] = rows(container);
    expect(field(row, "allotment")).toBe("AL-1");
    expect(field(row, "do")).toBe("DO-9");
    expect(field(row, "net")).toBe("₹12,34,567.89");
  });
});

describe("bookings_list_implements_port_against_mock", () => {
  it("calls only getPending and getStatus, within limit, and pages with the cursor", async () => {
    const client = mockClient(
      [page([{ ...complete, id: 10, ref: "P-10" }], "p2"), page([{ ...complete, id: 11, ref: "P-11" }], null)],
      [page([{ ...complete, id: 20, ref: "S-20" }], null)],
    );
    const { container } = render(<BookingsList client={client} />);
    await waitFor(() => expect(rows(container)).toHaveLength(2));

    fireEvent.click(screen.getByRole("button", { name: "Load more" }));
    await waitFor(() => expect(rows(container)).toHaveLength(3));

    expect(client.getPending).toHaveBeenCalledTimes(2);
    expect(client.getPending.mock.calls[0][0].cursor).toBeUndefined();
    expect(client.getPending.mock.calls[1][0].cursor).toBe("p2");
    expect(client.getStatus).toHaveBeenCalledTimes(1);
    for (const [q] of [...client.getPending.mock.calls, ...client.getStatus.mock.calls]) {
      expect(q.limit).toBeGreaterThanOrEqual(1);
      expect(q.limit).toBeLessThanOrEqual(200);
    }
    expect(screen.queryByRole("button", { name: "Load more" })).toBeNull();
    expect(rows(container).map((r) => r.dataset.bookingId)).toEqual(["10", "11", "20"]);

    expect(client.getDashboard).not.toHaveBeenCalled();
    expect(client.listEvents).not.toHaveBeenCalled();
    for (const op of WRITE_OPS) expect(client[op]).not.toHaveBeenCalled();
  });

  it("pages the status read when its next_cursor is set", async () => {
    const client = mockClient(
      [page([])],
      [page([{ ...complete, id: 20 }], "s2"), page([{ ...complete, id: 21 }], null)],
    );
    const { container } = render(<BookingsList client={client} />);
    await waitFor(() => expect(rows(container)).toHaveLength(1));
    fireEvent.click(screen.getByRole("button", { name: "Load more" }));
    await waitFor(() => expect(rows(container)).toHaveLength(2));
    expect(client.getStatus.mock.calls[1][0].cursor).toBe("s2");
    expect(client.getPending).toHaveBeenCalledTimes(1);
  });

  it("has no Load more when both next_cursor values are null", async () => {
    const client = mockClient([page([complete])], [page([])]);
    const { container } = render(<BookingsList client={client} />);
    await waitFor(() => expect(rows(container)).toHaveLength(1));
    expect(screen.queryByRole("button", { name: "Load more" })).toBeNull();
  });

  it("renders the getPending contract fixture as one row with no error", async () => {
    const client = mockClient([page(fixture.items, fixture.next_cursor)], [page([])]);
    const { container } = render(<BookingsList client={client} />);
    await waitFor(() => expect(rows(container)).toHaveLength(1));
    const [row] = rows(container);
    expect(row.dataset.bookingId).toBe("101");
    expect(row.dataset.state).toBe("INCOMPLETE");
    expect(field(row, "reason")).toBe("Counterparty missing · Price missing");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("lets an explicit server state win over the derived one", async () => {
    const client = mockClient([page([])], [page([{ id: 5, state: "CANCELLED" }])]);
    const { container } = render(<BookingsList client={client} />);
    await waitFor(() => expect(rows(container)).toHaveLength(1));
    const [row] = rows(container);
    expect(row.dataset.state).toBe("CANCELLED");
    expect(row.querySelector(".badge")?.textContent).toBe("CANCELLED");
    expect(row.querySelector(".badge.amber")).toBeNull();
  });
});

describe("bookings_list_errors_typed_zero_writes", () => {
  const cases = [
    { name: "500 INTERNAL", reply: problem(500, "INTERNAL"), want: { kind: "http", status: 500, code: "INTERNAL" } },
    { name: "503 BUSY", reply: problem(503, "BUSY"), want: { kind: "http", status: 503, code: "BUSY" } },
    { name: "504 DEADLINE", reply: problem(504, "DEADLINE"), want: { kind: "http", status: 504, code: "DEADLINE" } },
    { name: "network rejection", reply: new TypeError("Failed to fetch"), want: { kind: "network" } },
    { name: "unparseable item", reply: page([{ ref: "no id" }]), want: { kind: "parse" } },
  ] as const;

  for (const c of cases) {
    it(`${c.name}: typed error, Retry, rows kept, zero writes, no navigation`, async () => {
      const setItem = vi.spyOn(Storage.prototype, "setItem");
      const pushState = vi.spyOn(window.history, "pushState");
      const replaceState = vi.spyOn(window.history, "replaceState");
      const href = window.location.href;

      const direct = mockClient([], [c.reply]);
      const result = await fetchPage(direct, "status");
      expect(result.ok).toBe(false);
      if (!result.ok) expect(result.error).toMatchObject(c.want);

      const client = mockClient([page([])], [page([complete], "s2"), c.reply, page([{ ...complete, id: 2 }])]);
      const { container } = render(<BookingsList client={client} />);
      await waitFor(() => expect(rows(container)).toHaveLength(1));
      const before = container.querySelector("article")?.querySelectorAll(".row")[0].outerHTML;

      fireEvent.click(screen.getByRole("button", { name: "Load more" }));
      const alert = await screen.findByRole("alert");
      expect(alert.dataset.errorKind).toBe(c.want.kind);
      if (c.want.kind === "http") {
        expect(alert.dataset.errorStatus).toBe(String(c.want.status));
        expect(alert.dataset.errorCode).toBe(c.want.code);
      }
      expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
      expect(rows(container)).toHaveLength(1);
      expect(rows(container)[0].outerHTML).toBe(before);

      for (const op of WRITE_OPS) expect(client[op]).not.toHaveBeenCalled();
      expect(setItem).not.toHaveBeenCalled();
      expect(pushState).not.toHaveBeenCalled();
      expect(replaceState).not.toHaveBeenCalled();
      expect(window.location.href).toBe(href);

      fireEvent.click(screen.getByRole("button", { name: "Retry" }));
      await waitFor(() => expect(rows(container)).toHaveLength(2));
      expect(screen.queryByRole("alert")).toBeNull();
      expect(client.getStatus.mock.calls[2][0].cursor).toBe("s2");
      expect(setItem).not.toHaveBeenCalled();
    });
  }
});

describe("bookings_list view states", () => {
  it("loading: shows a loading status while the reads are in flight", () => {
    const client = mockClient(["never"], ["never"]);
    const { container } = render(<BookingsList client={client} />);
    expect(screen.getByRole("status").textContent).toBe("Loading bookings…");
    expect(rows(container)).toHaveLength(0);
  });

  it("empty: shows No bookings", async () => {
    const client = mockClient([page([])], [page([])]);
    const { container } = render(<BookingsList client={client} />);
    expect(await screen.findByText("No bookings")).toBeTruthy();
    expect(rows(container)).toHaveLength(0);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("loaded: shows one row per booking inside the panel", async () => {
    const client = mockClient([page([])], [page([complete, { ...complete, id: 2 }])]);
    const { container } = render(<BookingsList client={client} />);
    await waitFor(() => expect(rows(container)).toHaveLength(2));
    expect(container.querySelectorAll("article.panel .row")).toHaveLength(2);
    expect(screen.queryByRole("status")).toBeNull();
    expect(screen.queryByText("No bookings")).toBeNull();
  });

  it("error: shows the error and Retry when the first load fails", async () => {
    const client = mockClient([problem(503, "BUSY")], [page([])]);
    const { container } = render(<BookingsList client={client} />);
    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("Server busy");
    expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
    expect(rows(container)).toHaveLength(0);
  });
});

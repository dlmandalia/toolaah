import { cleanup, render, waitFor } from "@testing-library/react";
import { createElement } from "react";
import { afterEach, describe, expect, it } from "vitest";
import { MINUS, formatMoney, pricingName } from "../../src/lib";
import { BookingsList, fetchPage } from "../../src/screens/bookings_list";
import { complete, field, mockClient, page, rows } from "./helpers";

afterEach(cleanup);

async function renderRow(item: Record<string, unknown>): Promise<HTMLElement> {
  const client = mockClient([page([])], [page([item])]);
  const { container } = render(createElement(BookingsList, { client }));
  await waitFor(() => expect(rows(container)).toHaveLength(1));
  return rows(container)[0];
}

describe("bookings_list format (U1.88 src/lib helpers, string maths on i64)", () => {
  it("shows net with the lib formatMoney: Indian grouping, paise only when non-zero, U+2212 minus", async () => {
    expect(field(await renderRow({ ...complete, net_paise: "123456789" }), "net")).toBe(formatMoney("123456789"));
    cleanup();
    expect(field(await renderRow({ ...complete, net_paise: "-100000" }), "net")).toBe(`${MINUS}₹1,000`);
    cleanup();
    expect(field(await renderRow({ ...complete, net_paise: "9223372036854775807" }), "net")).toBe(
      "₹92,23,37,20,36,85,47,758.07",
    );
  });

  it("shows qty with the lib formatQty in the row's unit at 4 places", async () => {
    expect(field(await renderRow({ ...complete, qty: { value: "123456780000", unit_code: "kg" } }), "qty")).toBe(
      "1,23,45,678.0000kg",
    );
    cleanup();
    expect(field(await renderRow({ ...complete, qty: { value: "-25000", unit_code: "g" } }), "qty")).toBe(
      `${MINUS}2.5000g`,
    );
  });

  it("shows pricing type with the lib pricingName", async () => {
    expect(field(await renderRow({ ...complete, pricing_type: "FIXED_MCX" }), "pricing_type")).toBe(
      pricingName("FIXED_MCX"),
    );
  });

  it("rejects an i64 string outside i64 as a typed parse error instead of throwing at render", async () => {
    const client = mockClient([], [page([{ ...complete, net_paise: "9223372036854775808" }])]);
    const result = await fetchPage(client, "status");
    expect(result.ok).toBe(false);
    if (!result.ok) expect(result.error.kind).toBe("parse");
  });
});

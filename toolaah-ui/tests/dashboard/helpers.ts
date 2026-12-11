import type { DashboardRow } from "../../src/screens/dashboard";

export type GetDashboardReq = { cursor?: string; limit: number };
export type GetDashboardRes = { status: number; body: unknown };

/** Rows of the rendered table body, with their `data-row` kind and cell texts. */
export function bodyRows(container: HTMLElement): { kind: string | null; cells: string[] }[] {
  return Array.from(container.querySelectorAll("tbody tr")).map((tr) => ({
    kind: tr.getAttribute("data-row"),
    cells: Array.from(tr.querySelectorAll("td")).map((td) => td.textContent ?? ""),
  }));
}

/** Independent BigInt sum of a fixture group (party, FY start year, commodity, unit). */
export function fixtureSum(
  rows: DashboardRow[],
  partyId: string,
  months: string[],
  commodity: string,
  unit: string,
): { qty: bigint; value: bigint } {
  let qty = 0n;
  let value = 0n;
  for (const r of rows) {
    if (
      r.party_id === partyId &&
      months.includes(r.period) &&
      r.commodity_code === commodity &&
      r.unit_code === unit
    ) {
      qty += BigInt(r.net_qty_e4);
      value += BigInt(r.net_value);
    }
  }
  return { qty, value };
}

export function deferred<T>(): { promise: Promise<T>; resolve: (v: T) => void } {
  let resolve!: (v: T) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

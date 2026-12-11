import { vi } from "vitest";
import type { ReadAnswer } from "../../src/screens/pending_delivery";

/** A quantity of whole units as the 1e-4 scaled string the API sends. */
export function q(units: number, unit_code = "kg") {
  return { value: `${units * 10000}`, unit_code };
}

export function row(promised_date: string | null, pending: number, incomplete = 0, unit = "kg") {
  return { promised_date, pending: q(pending, unit), incomplete_qty: q(incomplete, unit) };
}

export function commodity(
  commodity_id: number,
  commodity_name: string,
  unit_code: string,
  [booked, delivered, pending]: [number, number, number],
  rows: unknown[],
  netted?: number,
) {
  return {
    commodity_id,
    commodity_name,
    unit_code,
    booked: q(booked, unit_code),
    delivered: q(delivered, unit_code),
    ...(netted === undefined ? {} : { netted: q(netted, unit_code) }),
    pending: q(pending, unit_code),
    rows,
  };
}

export function grand(
  commodity_id: number,
  commodity_name: string,
  unit_code: string,
  [booked, delivered, pending]: [number, number, number],
  netted?: number,
) {
  return {
    commodity_id,
    commodity_name,
    unit_code,
    booked: q(booked, unit_code),
    delivered: q(delivered, unit_code),
    ...(netted === undefined ? {} : { netted: q(netted, unit_code) }),
    pending: q(pending, unit_code),
  };
}

/** A quantity from its 1e-4 scaled string, for fractional figures. */
export function qe4(value: string, unit_code = "kg") {
  return { value, unit_code };
}

/**
 * api.md §7 v061 golden G-61-7 as a Silver kg line: T1 qty 5 delivered 5.1 and T2 qty 5 delivered 4.7
 * give booked 10, delivered 9.7, netted 0.1, pending 0.2. `pending` and `netted` may be overridden.
 */
export function g617(over: { netted?: string; pending?: string } = {}) {
  return {
    commodity_id: 3,
    commodity_name: "Silver",
    unit_code: "kg",
    booked: qe4("100000"),
    delivered: qe4("97000"),
    netted: qe4(over.netted ?? "1000"),
    pending: qe4(over.pending ?? "2000"),
  };
}

/** PRD v0.55 party A: sell 100 − 35 = 65 (dated rows + 'No date' 5), buy 30 in its own section. */
export const PARTY_A = {
  party_id: 1,
  party_name: "A Traders",
  buy: [commodity(3, "Silver", "kg", [30, 0, 30], [row("2026-12-10", 30)])],
  sell: [
    commodity(3, "Silver", "kg", [100, 35, 65], [
      row(null, 5),
      row("2026-12-05", 40),
      row("2026-12-08", 20, 10),
    ]),
  ],
};

/** PRD v0.55 party B, in its own section, with a zero 'No date' row. */
export const PARTY_B = {
  party_id: 2,
  party_name: "B Metals",
  buy: [],
  sell: [commodity(3, "Silver", "kg", [50, 10, 40], [row("2026-12-06", 40), row(null, 0)])],
};

/** The PRD v0.55 all-party snapshot. */
export const PRD = {
  parties: [PARTY_A, PARTY_B],
  grand_totals: {
    buy: [grand(3, "Silver", "kg", [30, 0, 30])],
    sell: [grand(3, "Silver", "kg", [150, 45, 105])],
  },
};

export function ok(body: unknown): ReadAnswer {
  return { status: 200, body };
}

export function problem(status: number, code_num: number): ReadAnswer {
  return {
    status,
    body: { type: `urn:toolaah:err:${code_num}`, title: "error", status, code_num, trace_id: "t-1" },
  };
}

/** A zero-argument read port that answers from the queue, then repeats the last answer. */
export function mockRead(...answers: (ReadAnswer | Error)[]) {
  const queue = [...answers];
  return vi.fn(() => {
    const next = queue.length > 1 ? queue.shift()! : queue[0];
    return next instanceof Error ? Promise.reject(next) : Promise.resolve(next);
  });
}

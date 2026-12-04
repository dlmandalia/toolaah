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
) {
  return {
    commodity_id,
    commodity_name,
    unit_code,
    booked: q(booked, unit_code),
    delivered: q(delivered, unit_code),
    pending: q(pending, unit_code),
    rows,
  };
}

export function grand(
  commodity_id: number,
  commodity_name: string,
  unit_code: string,
  [booked, delivered, pending]: [number, number, number],
) {
  return {
    commodity_id,
    commodity_name,
    unit_code,
    booked: q(booked, unit_code),
    delivered: q(delivered, unit_code),
    pending: q(pending, unit_code),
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

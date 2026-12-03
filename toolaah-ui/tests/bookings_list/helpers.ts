import { vi } from "vitest";
import type { components } from "../../src/api/gen";
import type { ReadResult } from "../../src/screens/bookings_list";

type Problem = components["schemas"]["Problem"];

export function page(items: unknown[], next_cursor: string | null = null): ReadResult {
  return { status: 200, data: { items, next_cursor } };
}

const CODE_NUM = { INTERNAL: 9001, BUSY: 3004, DEADLINE: 3003 } as const;

export function problem(status: 500 | 503 | 504, code: keyof typeof CODE_NUM): ReadResult {
  const error: Problem = {
    type: `urn:toolaah:err:${code}`,
    title: code.toLowerCase(),
    status,
    code,
    code_num: CODE_NUM[code],
    trace_id: "t-1",
  };
  return { status, error };
}

type Reply = ReadResult | Error | "never";

function reply(r: Reply): Promise<ReadResult> {
  if (r === "never") return new Promise<ReadResult>(() => {});
  if (r instanceof Error) return Promise.reject(r);
  return Promise.resolve(r);
}

/** A mock of the generated client: the two reads plus every write operation, so tests can prove zero writes. */
export function mockClient(pending: Reply[], status: Reply[]) {
  const queue = { pending: [...pending], status: [...status] };
  return {
    getPending: vi.fn((_q: { cursor?: string; limit?: number }) => reply(queue.pending.shift() ?? page([]))),
    getStatus: vi.fn((_q: { cursor?: string; limit?: number }) => reply(queue.status.shift() ?? page([]))),
    getDashboard: vi.fn(),
    listEvents: vi.fn(),
    createTrade: vi.fn(),
    patchTrade: vi.fn(),
    fixTrade: vi.fn(),
    cancelTrade: vi.fn(),
    sideFixTrade: vi.fn(),
  };
}

export const WRITE_OPS = ["createTrade", "patchTrade", "fixTrade", "cancelTrade", "sideFixTrade"] as const;

export function rows(container: HTMLElement): HTMLElement[] {
  return Array.from(container.querySelectorAll<HTMLElement>(".row"));
}

export function field(row: HTMLElement, name: string): string {
  return row.querySelector(`[data-field="${name}"]`)?.textContent ?? "<absent>";
}

export const complete = {
  id: 1,
  ref: "BK-1",
  side: "sell",
  pricing_type: "OUTRIGHT",
  counterparty_id: 12,
  commodity_id: 3,
  qty: { value: "1200000", unit_code: "kg" },
  gst_incl_price_paise: "9400000",
};

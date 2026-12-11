import { vi } from "vitest";
import type { Answer, Banner, BannerPage, Escalated, QueryEscalateClient } from "../../src/screens/query_escalate";

export const ESCALATED: Escalated = { ask: "ESCALATED", banner_id: 7, outbox_id: 41 };

export function banner(ask_id: number, actor = "Ravi"): Banner {
  return { ask_id, at: `2027-01-15T03:0${ask_id % 10}:00Z`, actor };
}

export function page(items: Banner[], next_cursor?: string): Answer<BannerPage> {
  return { status: 200, data: next_cursor === undefined ? { items } : { items, next_cursor } };
}

export function refused<T>(status: number, code_num: number, code: string): Answer<T> {
  return { status, error: { status, code, code_num, trace_id: `t-${code_num}` } };
}

/** A mock client: banners answer from `pages` in order (then the last page again), escalate from `escalate`. */
export function mockClient(opts: { pages?: Answer<BannerPage>[]; escalate?: Answer<Escalated>[] } = {}) {
  const pages = [...(opts.pages ?? [page([])])];
  const replies = [...(opts.escalate ?? [])];
  const client = {
    escalateAsk: vi.fn<QueryEscalateClient["escalateAsk"]>(() =>
      Promise.resolve(replies.shift() ?? { status: 200, data: ESCALATED }),
    ),
    listBanners: vi.fn<QueryEscalateClient["listBanners"]>(() =>
      Promise.resolve((pages.length > 1 ? pages.shift() : pages[0]) ?? page([])),
    ),
  };
  return client;
}

export type MockClient = ReturnType<typeof mockClient>;

import { parseOverview, parsePage, type Overview, type Page, type ResultShapeError } from "./parse";

export type GetPageReq = { cursor?: string; limit: number };
export type GetPage = (req: GetPageReq) => Promise<{ status: number; body: unknown }>;

/** The Overview's reads: `GET /status` and `GET /pending`, one page per call. */
export type OverviewPort = { getStatus: GetPage; getPending: GetPage };

export type OverviewError =
  | { kind: "PROBLEM"; status: 500 | 503 | 504; code: string; detail?: string; trace_id: string }
  | { kind: "NETWORK" }
  | ResultShapeError
  | { kind: "UNEXPECTED_RESPONSE"; status: number };

export type PageCall = { ok: true; page: Page } | { ok: false; error: OverviewError };
export type OverviewCall = { ok: true; overview: Overview } | { ok: false; error: OverviewError };

const PAGE_LIMIT = 200;

function isProblemStatus(status: number): status is 500 | 503 | 504 {
  return status === 500 || status === 503 || status === 504;
}

/** One page from `get`: maps every outcome to a page or a typed error. */
export async function callPage(get: GetPage, req: GetPageReq): Promise<PageCall> {
  let res: { status: number; body: unknown };
  try {
    res = await get(req);
  } catch {
    return { ok: false, error: { kind: "NETWORK" } };
  }
  const { status, body } = res;
  if (status === 200) return parsePage(body);
  if (isProblemStatus(status)) {
    if (
      typeof body === "object" &&
      body !== null &&
      "code" in body &&
      typeof body.code === "string" &&
      "trace_id" in body &&
      typeof body.trace_id === "string"
    ) {
      const detail = "detail" in body && typeof body.detail === "string" ? body.detail : undefined;
      return {
        ok: false,
        error: {
          kind: "PROBLEM",
          status,
          code: body.code,
          trace_id: body.trace_id,
          ...(detail === undefined ? {} : { detail }),
        },
      };
    }
  }
  return { ok: false, error: { kind: "UNEXPECTED_RESPONSE", status } };
}

/** Every page of one read, `limit=200`, following `next_cursor`; the first error ends it. */
export async function allItems(get: GetPage): Promise<{ ok: true; items: unknown[] } | { ok: false; error: OverviewError }> {
  const items: unknown[] = [];
  let cursor: string | undefined;
  for (;;) {
    const res = await callPage(get, cursor === undefined ? { limit: PAGE_LIMIT } : { cursor, limit: PAGE_LIMIT });
    if (!res.ok) return res;
    items.push(...res.page.items);
    const next = res.page.next_cursor;
    if (next === null || next === "") return { ok: true, items };
    cursor = next;
  }
}

/** The only path to the port: every page of both reads, then the parsed Overview or a typed error. */
export async function callOverview(port: OverviewPort): Promise<OverviewCall> {
  const [status, pending] = await Promise.all([allItems(port.getStatus), allItems(port.getPending)]);
  if (!status.ok) return status;
  if (!pending.ok) return pending;
  return parseOverview(status.items, pending.items);
}

import { vi } from "vitest";
import type { components } from "../../src/api/gen";
import type { DocFileResult, DoClient, DoWriteResult } from "../../src/screens/do";

type Problem = components["schemas"]["Problem"];

export const CHECK_IDS = [
  "price_fixed",
  "invoice_linked",
  "invoice_bars_match",
  "invoice_totals_match",
  "collector_matches",
  "one_issuer",
  "one_company",
  "one_logistics",
] as const;

export const PARTS = ["DO", "PACKING_LIST", "AUTHORITY_LETTER", "COLLECTOR_ID"] as const;

export const SHA_A = "a".repeat(12) + "0123456789abcdef".repeat(3) + "0".repeat(4);
export const SHA_B = "b".repeat(64);
export const SHA_C = "c".repeat(64);

/** The base view: no DO yet, invoice linked, every check passing, every pack part present, no versions. */
export function baseView(): Record<string, unknown> {
  return {
    do_id: null,
    do_number: null,
    invoice_no: "GST/26-27/77",
    vault_id: 3,
    trades: [
      { trade_id: 10, rate: "94000" },
      { trade_id: 11, rate: "94000" },
    ],
    collector: { name: "Ravi Kumar", aadhaar: "1234 5678 9012" },
    checks: CHECK_IDS.map((id) => ({ id, pass: true })),
    versions: [],
    pack: [
      { part: "DO", present: true, doc_id: 70, version: 2 },
      { part: "PACKING_LIST", present: true, doc_id: 71, version: 1 },
      { part: "AUTHORITY_LETTER", present: true, doc_id: 72, version: 1 },
      { part: "COLLECTOR_ID", present: true },
    ],
  };
}

export function withCheck(view: Record<string, unknown>, id: string, pass: boolean, reason?: string) {
  const checks = (view.checks as { id: string }[]).map((c) => (c.id === id ? { id, pass, reason } : c));
  return { ...view, checks };
}

export function withPart(view: Record<string, unknown>, part: string, present: boolean) {
  const pack = (view.pack as { part: string }[]).map((p) => (p.part === part ? { part, present } : p));
  return { ...view, pack };
}

const CODE_NUM: Record<string, number> = {
  UNAUTHORIZED: 1005,
  NOT_FOUND: 1004,
  SERIES_CONFLICT: 2007,
  BLOCKED_DO: 2006,
  INTERNAL: 9001,
  BUSY: 3004,
  DEADLINE: 3003,
};

export function problem(status: number, code: Problem["code"], detail?: string): Problem {
  return {
    type: `urn:toolaah:err:${code}`,
    title: code.toLowerCase(),
    status,
    code,
    code_num: CODE_NUM[code] ?? 0,
    trace_id: `t-${status}`,
    ...(detail === undefined ? {} : { detail }),
  };
}

export function refused(status: number, code: Problem["code"], detail?: string): DoWriteResult {
  return { status, error: problem(status, code, detail) } as DoWriteResult;
}

type SavedWarning = { name: string; invoice_net_paise: number; allotted_paise?: number };

export function saved(id: number, version: number, status: 200 | 201 = 201, warning?: SavedWarning): DoWriteResult {
  return { status, data: { id, version, ...(warning === undefined ? {} : { warning }) } };
}

/** CR-087 warning: invoice net 1 rupee 1 paise over the allotted amount. */
export const MISMATCH = { name: "invoice_amount_mismatch", invoice_net_paise: 270045101, allotted_paise: 270045000 };

/** CR-107 warning: a rate is missing, so there is no allotted amount. */
export const RATE_MISSING = { name: "rate_missing", invoice_net_paise: 270045101 };

export const inProgress: DoWriteResult = { status: 202, data: { state: "IN_PROGRESS" } };

export function file(): DocFileResult {
  return { status: 200, data: new Blob(["pdf-bytes"], { type: "application/octet-stream" }) };
}

type Reply<T> = T | Error | "never";

function reply<T>(r: Reply<T>): Promise<T> {
  if (r === "never") return new Promise<T>(() => {});
  if (r instanceof Error) return Promise.reject(r);
  return Promise.resolve(r);
}

/** Generated write operations the DO screen must never call. */
export const OTHER_OPS = ["createDelivery", "createTrade", "patchTrade", "createProforma", "commitAlloc"] as const;

/** A mock of the generated client: the three DO calls plus other operations, so tests prove nothing else is called. */
export function mockClient(
  opts: { create?: Reply<DoWriteResult>[]; approve?: Reply<DoWriteResult>[]; file?: Reply<DocFileResult>[] } = {},
) {
  const queue = { create: [...(opts.create ?? [])], approve: [...(opts.approve ?? [])], file: [...(opts.file ?? [])] };
  const others = Object.fromEntries(OTHER_OPS.map((op) => [op, vi.fn()])) as Record<
    (typeof OTHER_OPS)[number],
    ReturnType<typeof vi.fn>
  >;
  return {
    createDo: vi.fn<DoClient["createDo"]>(() => reply(queue.create.shift() ?? saved(55, 1))),
    approveDo: vi.fn<DoClient["approveDo"]>(() => reply(queue.approve.shift() ?? saved(55, 2, 200))),
    getDocFile: vi.fn<DoClient["getDocFile"]>(() => reply(queue.file.shift() ?? file())),
    ...others,
  };
}

export type MockClient = ReturnType<typeof mockClient>;

export function otherCalls(client: MockClient): number {
  return OTHER_OPS.reduce((n, op) => n + client[op].mock.calls.length, 0);
}

export function totalCalls(client: MockClient): number {
  return (
    client.createDo.mock.calls.length +
    client.approveDo.mock.calls.length +
    client.getDocFile.mock.calls.length +
    otherCalls(client)
  );
}

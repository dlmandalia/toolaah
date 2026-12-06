import { vi } from "vitest";
import type { Answer, BindPrompt, Confirmed, InvoiceSupersedeClient, Problem } from "../../src/screens/invoice_supersede";

export const PROMPT: BindPrompt = { token: "tok-82-83", prompt: "Inv 1043 replaces 1042?" };
export const CONFIRMED: Confirmed = { old: "SUPERSEDED", new: "CURRENT", adjust_id: 501 };

const NAMES: Record<number, string> = {
  2019: "INVOICE_STATE",
  2023: "BIND_TOKEN_STALE",
  9001: "INTERNAL",
};

export function problem(status: number, code_num: number): Problem {
  return { status, code: NAMES[code_num] ?? "INTERNAL", code_num, trace_id: `t-${code_num}` };
}

export function refused<T>(status: number, code_num: number): Answer<T> {
  return { status, error: problem(status, code_num) };
}

type Reply<T> = Answer<T> | Error;

function reply<T>(r: Reply<T>): Promise<Answer<T>> {
  return r instanceof Error ? Promise.reject(r) : Promise.resolve(r);
}

/** A mock client: the prompt answers 201 with `PROMPT`, confirm answers from `confirm` in order, then 200. */
export function mockClient(opts: { prompt?: Reply<BindPrompt>; confirm?: Reply<Confirmed>[] } = {}) {
  const queue = [...(opts.confirm ?? [])];
  const client = {
    createInvoiceBindPrompt: vi.fn<InvoiceSupersedeClient["createInvoiceBindPrompt"]>(() =>
      reply(opts.prompt ?? { status: 201, data: PROMPT }),
    ),
    confirmInvoiceSupersede: vi.fn<InvoiceSupersedeClient["confirmInvoiceSupersede"]>(() =>
      reply(queue.shift() ?? { status: 200, data: CONFIRMED }),
    ),
  };
  return client;
}

export type MockClient = ReturnType<typeof mockClient>;

/** The one call the Receipts screen makes, and the local wrapper that types every answer. Types come from the generated OpenAPI schema only. */
import type { components, operations } from "../../api/gen";
import { isProblem, type ReceiptsError } from "./errors";

export type { Problem, Qty } from "../../api/gen";

type Op = operations["createReceipt"];
type InProgress = components["schemas"]["InProgress"];
type ProblemStatus = 401 | 404 | 409 | 422 | 500 | 503 | 504;

export interface CreateReceiptArgs {
  header: Op["parameters"]["header"];
  body: Op["requestBody"]["content"]["application/json"];
}

/** The HTTP status and parsed body of a `POST /receipts` answer. */
export type CreateReceiptResponse =
  | { status: 200; body: Op["responses"][200]["content"]["application/json"] }
  | { status: 202; body: InProgress }
  | { status: ProblemStatus; body: Op["responses"][ProblemStatus]["content"]["application/problem+json"] };

/** Injected generated-client function. Resolves with any answer; rejects only when no answer arrived. */
export type CreateReceipt = (args: CreateReceiptArgs) => Promise<CreateReceiptResponse>;

export type CreateReceiptResult = { ok: true; state: "saved" | "in_progress" } | { ok: false; error: ReceiptsError };

const PROBLEM_STATUSES: readonly number[] = [401, 404, 409, 422, 500, 503, 504];

/** Calls `createReceipt` once and maps every outcome, a rejection included, into a typed result. Never throws. */
export async function callCreateReceipt(createReceipt: CreateReceipt, args: CreateReceiptArgs): Promise<CreateReceiptResult> {
  let res: unknown;
  try {
    res = await createReceipt(args);
  } catch {
    return { ok: false, error: { kind: "NETWORK" } };
  }
  if (typeof res !== "object" || res === null) return { ok: false, error: { kind: "UNEXPECTED_RESPONSE", status: null } };
  const { status, body } = res as { status?: unknown; body?: unknown };
  const st = typeof status === "number" ? status : null;
  if (st === 200) return { ok: true, state: "saved" };
  if (st === 202 && typeof body === "object" && body !== null && (body as { state?: unknown }).state === "IN_PROGRESS") {
    return { ok: true, state: "in_progress" };
  }
  if (st !== null && PROBLEM_STATUSES.includes(st) && isProblem(body)) {
    return {
      ok: false,
      error: {
        kind: "PROBLEM",
        status: st,
        code: body.code,
        ...(body.detail === undefined ? {} : { detail: body.detail }),
        fields: body.fields ?? [],
        trace_id: body.trace_id,
      },
    };
  }
  return { ok: false, error: { kind: "UNEXPECTED_RESPONSE", status: st } };
}

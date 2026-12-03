import type { operations, TradePatch } from "../../api/gen";
import { parseImpact, type ImpactChange, type ImpactShapeError } from "./parse";

type PreviewOp = operations["previewAllotmentImpact"];

/** Query of GET /allotments/impact: `patch` is the JSON-encoded TradePatch. */
export type PreviewAllotmentImpactQuery = PreviewOp["parameters"]["query"];

/** Raw answer: HTTP status and the decoded JSON body (200 body or problem+json). */
export type PreviewAllotmentImpactResponse = { status: number; body: unknown };

/** The only client call the panel may make. Read-only: no write or precondition headers. */
export type ImpactClient = {
  previewAllotmentImpact: (query: PreviewAllotmentImpactQuery) => Promise<PreviewAllotmentImpactResponse>;
};

export type ImpactError =
  | { kind: "PROBLEM"; status: number; code: string; detail?: string; trace_id: string }
  | { kind: "NETWORK" }
  | ImpactShapeError
  | { kind: "UNEXPECTED_RESPONSE"; status: number };

export type PreviewResult = { ok: true; changes: ImpactChange[] } | { ok: false; error: ImpactError };

const PROBLEM_STATUSES = new Set<number>([401, 404, 500, 503, 504]);

/** JSON with sorted object keys, so equal patches give equal strings. */
export function stableJson(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(stableJson).join(",")}]`;
  if (typeof value === "object" && value !== null) {
    const entries = Object.entries(value)
      .filter(([, v]) => v !== undefined)
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0));
    return `{${entries.map(([k, v]) => `${JSON.stringify(k)}:${stableJson(v)}`).join(",")}}`;
  }
  return JSON.stringify(value);
}

function asProblem(status: number, body: unknown): ImpactError | null {
  if (typeof body !== "object" || body === null) return null;
  const b = body as Record<string, unknown>;
  if (typeof b.code !== "string" || typeof b.trace_id !== "string" || b.status !== status) return null;
  return {
    kind: "PROBLEM",
    status,
    code: b.code,
    ...(typeof b.detail === "string" ? { detail: b.detail } : {}),
    trace_id: b.trace_id,
  };
}

/** Maps every outcome of one preview call into a success or an ImpactError. Never throws. */
export async function callPreview(
  client: ImpactClient,
  tradeId: number,
  patch: TradePatch,
): Promise<PreviewResult> {
  let res: PreviewAllotmentImpactResponse | undefined;
  try {
    res = await client.previewAllotmentImpact({ trade_id: tradeId, patch: stableJson(patch) });
  } catch {
    return { ok: false, error: { kind: "NETWORK" } };
  }
  if (typeof res !== "object" || res === null || typeof res.status !== "number") {
    return { ok: false, error: { kind: "NETWORK" } };
  }
  if (res.status === 200) {
    const parsed = parseImpact(res.body, tradeId);
    return parsed.ok ? { ok: true, changes: parsed.changes } : { ok: false, error: parsed.error };
  }
  const problem = PROBLEM_STATUSES.has(res.status) ? asProblem(res.status, res.body) : null;
  return { ok: false, error: problem ?? { kind: "UNEXPECTED_RESPONSE", status: res.status } };
}

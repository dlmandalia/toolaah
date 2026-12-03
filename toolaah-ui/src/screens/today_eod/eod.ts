/** End-of-day check (FR-28): request/answer types, result parser and the one call wrapper. */

/** EOD import file cap (04-lld/01-budgets-core.md row M19). */
export const MAX_EOD_FILE_BYTES = 10 * 1024 * 1024;

export type EodRequest = { date: string; file: File; idempotencyKey: string };
export type EodAnswer = { status: number; body: unknown };
/** Supplied by the wiring unit (U2.07); it owns how the file goes over the wire. */
export type RunEod = (req: EodRequest) => Promise<EodAnswer>;

/** ReconKind from contracts/ports/src/dto.rs, minus the nightly MISMATCH (FR-81). */
export const EOD_KINDS = ["MISSING", "ALTERED", "EXTRA", "VALUE_DIFF"] as const;
export type EodKind = (typeof EOD_KINDS)[number];

export const EOD_KIND_LABELS: Record<EodKind, string> = {
  MISSING: "Missing",
  ALTERED: "Altered",
  EXTRA: "Extra",
  VALUE_DIFF: "Value diff",
};

export type EodFinding = { kind: EodKind; detail: string };
export type EodResult = { date: string; mismatches: EodFinding[] };

export type EodError =
  | { kind: "VALIDATION"; message: string }
  | { kind: "PROBLEM"; status: number; code: string; detail?: string; trace_id: string }
  | { kind: "NETWORK" }
  | { kind: "RESULT_SHAPE" }
  | { kind: "UNEXPECTED_RESPONSE"; status: number };

export type EodParse = { ok: true; value: EodResult } | { ok: false; error: { kind: "RESULT_SHAPE" } };

export type EodOutcome =
  | { ok: true; value: { state: "DONE"; result: EodResult } | { state: "IN_PROGRESS" } }
  | { ok: false; error: EodError };

/** Problem statuses listed for POST /recon/eod in contracts/openapi/paths/recon.yaml. */
const PROBLEM_STATUSES = new Set([401, 422, 500, 503, 504]);

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

function isKind(v: unknown): v is EodKind {
  return typeof v === "string" && (EOD_KINDS as readonly string[]).includes(v);
}

/** Pure; never throws. Anything outside the four kinds is a RESULT_SHAPE failure. */
export function parseEodResult(body: unknown): EodParse {
  const shape = { ok: false, error: { kind: "RESULT_SHAPE" } } as const;
  if (!isRecord(body) || typeof body.date !== "string" || !Array.isArray(body.mismatches)) return shape;
  const mismatches: EodFinding[] = [];
  for (const item of body.mismatches) {
    if (!isRecord(item) || !isKind(item.kind) || typeof item.detail !== "string") return shape;
    mismatches.push({ kind: item.kind, detail: item.detail });
  }
  return { ok: true, value: { date: body.date, mismatches } };
}

function toProblem(status: number, body: unknown): EodError {
  if (!isRecord(body) || typeof body.code !== "string" || typeof body.trace_id !== "string") {
    return { kind: "UNEXPECTED_RESPONSE", status };
  }
  return {
    kind: "PROBLEM",
    status,
    code: body.code,
    trace_id: body.trace_id,
    ...(typeof body.detail === "string" ? { detail: body.detail } : {}),
  };
}

/** Every runEod call goes through here; the result is a success or an EodError, never a throw. */
export async function callEod(runEod: RunEod, req: EodRequest): Promise<EodOutcome> {
  if (req.file.size > MAX_EOD_FILE_BYTES) {
    return { ok: false, error: { kind: "VALIDATION", message: "File is over 10 MB. Choose a smaller file." } };
  }
  let answer: EodAnswer;
  try {
    answer = await runEod(req);
  } catch {
    return { ok: false, error: { kind: "NETWORK" } };
  }
  const { status, body } = answer;
  if (status === 200) {
    const parsed = parseEodResult(body);
    return parsed.ok ? { ok: true, value: { state: "DONE", result: parsed.value } } : parsed;
  }
  if (status === 202) {
    return isRecord(body) && body.state === "IN_PROGRESS"
      ? { ok: true, value: { state: "IN_PROGRESS" } }
      : { ok: false, error: { kind: "UNEXPECTED_RESPONSE", status } };
  }
  if (PROBLEM_STATUSES.has(status)) return { ok: false, error: toProblem(status, body) };
  return { ok: false, error: { kind: "UNEXPECTED_RESPONSE", status } };
}

/** Today's business date (YYYY-MM-DD) in Asia/Kolkata. */
export function kolkataToday(now: Date = new Date()): string {
  const parts = new Intl.DateTimeFormat("en-US", {
    timeZone: "Asia/Kolkata",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
  }).formatToParts(now);
  const part = (type: string) => parts.find((p) => p.type === type)?.value ?? "";
  return `${part("year")}-${part("month")}-${part("day")}`;
}

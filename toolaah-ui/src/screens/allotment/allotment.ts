import type { operations, Problem } from "../../api/gen";

type RunOp = operations["runAllotment"];
type UploadOp = operations["uploadManualAllotment"];
type DocFileOp = operations["getDocFile"];

export type RunAllotmentBody = RunOp["requestBody"]["content"]["application/json"];
export type RunAllotmentHeaders = Pick<RunOp["parameters"]["header"], "Idempotency-Key" | "X-Source">;
export type UploadHeaders = Pick<UploadOp["parameters"]["header"], "Idempotency-Key" | "X-Source">;
export type XlsxContentType = keyof UploadOp["requestBody"]["content"];
export type DocFilePath = DocFileOp["parameters"]["path"];

export const XLSX_CONTENT_TYPE: XlsxContentType =
  "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";
export const MAX_UPLOAD_BYTES = 10 * 1024 * 1024;

/** What an injected client call resolves to: the HTTP status and the decoded body. */
export type ApiResponse = { status: number; body: unknown };

export type RunAllotmentFn = (req: { body: RunAllotmentBody; headers: RunAllotmentHeaders }) => Promise<ApiResponse>;
/** The body is the picked File/Blob itself, never multipart. */
export type UploadManualAllotmentFn = (req: {
  body: Blob;
  contentType: XlsxContentType;
  headers: UploadHeaders;
}) => Promise<ApiResponse>;
export type GetDocFileFn = (req: { path: DocFilePath }) => Promise<ApiResponse>;

/** The only three calls the screen makes (generated operations runAllotment, uploadManualAllotment, getDocFile). */
export type AllotmentApi = {
  runAllotment: RunAllotmentFn;
  uploadManualAllotment: UploadManualAllotmentFn;
  getDocFile: GetDocFileFn;
};

/** int64 ids: a JS number, or a digit string when the server sends one. */
export type Id = number | string;
export type PlanLine = { bar_id: Id; trade_id: Id; pinned: boolean };
/** Mirrors contracts/ports/src/dto.rs Plan / PlanLine. */
export type Plan = { lines: PlanLine[] };

export type PartyFile = {
  party_id: number;
  party_name: string;
  doc_id: number;
  version: number;
  state: "awaiting_yes" | "sent";
};

export type ProblemField = NonNullable<Problem["fields"]>[number];

export type AllotmentError =
  | { kind: "VALIDATION"; message: string }
  | {
      kind: "PROBLEM";
      status: number;
      code: string;
      detail?: string;
      fields: ProblemField[];
      trace_id: string;
    }
  | { kind: "NETWORK"; message: string }
  | { kind: "PLAN_SHAPE"; message: string }
  | { kind: "UNEXPECTED_RESPONSE"; status: number };

export type PlanResult = { ok: true; plan: Plan } | { ok: false; error: AllotmentError & { kind: "PLAN_SHAPE" } };

export type AllotmentOutcome =
  | { ok: true; kind: "plan"; plan: Plan }
  | { ok: true; kind: "job"; job_id: Id }
  | { ok: true; kind: "in_progress" }
  | { ok: false; error: AllotmentError };

export type DocFileOutcome = { ok: true; blob: Blob } | { ok: false; error: AllotmentError };

function isRecord(v: unknown): v is Record<string, unknown> {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

function isId(v: unknown): v is Id {
  return (typeof v === "number" && Number.isSafeInteger(v)) || (typeof v === "string" && /^\d+$/.test(v));
}

const shapeError = (message: string): PlanResult => ({ ok: false, error: { kind: "PLAN_SHAPE", message } });

/** Pure, never throws. Ids stay as given (number or digit string). */
export function parsePlan(body: unknown): PlanResult {
  if (!isRecord(body) || !Array.isArray(body.lines)) return shapeError("The plan has no lines list.");
  const lines: PlanLine[] = [];
  for (const line of body.lines) {
    if (!isRecord(line) || !isId(line.bar_id) || !isId(line.trade_id) || typeof line.pinned !== "boolean") {
      return shapeError("A plan line is not {bar_id, trade_id, pinned}.");
    }
    lines.push({ bar_id: line.bar_id, trade_id: line.trade_id, pinned: line.pinned });
  }
  return { ok: true, plan: { lines } };
}

function problemOf(status: number, body: unknown): AllotmentError {
  if (!isRecord(body) || typeof body.code !== "string" || typeof body.trace_id !== "string") {
    return { kind: "UNEXPECTED_RESPONSE", status };
  }
  const fields = Array.isArray(body.fields)
    ? body.fields.filter(
        (f): f is ProblemField => isRecord(f) && typeof f.path === "string" && typeof f.rule === "string",
      )
    : [];
  return {
    kind: "PROBLEM",
    status,
    code: body.code,
    detail: typeof body.detail === "string" ? body.detail : undefined,
    fields: fields.map((f) => ({ path: f.path, rule: f.rule })),
    trace_id: body.trace_id,
  };
}

async function settle(call: () => Promise<ApiResponse>): Promise<ApiResponse | AllotmentError> {
  try {
    return await call();
  } catch (e) {
    return { kind: "NETWORK", message: e instanceof Error ? e.message : String(e) };
  }
}

/** The one wrapper for runAllotment / uploadManualAllotment: every result lands in AllotmentOutcome. */
export async function callAllotment(call: () => Promise<ApiResponse>): Promise<AllotmentOutcome> {
  const res = await settle(call);
  if ("kind" in res) return { ok: false, error: res };
  const { status, body } = res;
  if (status === 200) {
    const parsed = parsePlan(body);
    return parsed.ok ? { ok: true, kind: "plan", plan: parsed.plan } : parsed;
  }
  if (status === 202) {
    if (isRecord(body) && isId(body.job_id)) return { ok: true, kind: "job", job_id: body.job_id };
    if (isRecord(body) && body.state === "IN_PROGRESS") return { ok: true, kind: "in_progress" };
    return { ok: false, error: { kind: "UNEXPECTED_RESPONSE", status } };
  }
  return { ok: false, error: status >= 400 ? problemOf(status, body) : { kind: "UNEXPECTED_RESPONSE", status } };
}

/** Same wrapper for getDocFile: 200 must carry bytes. */
export async function callDocFile(call: () => Promise<ApiResponse>): Promise<DocFileOutcome> {
  const res = await settle(call);
  if ("kind" in res) return { ok: false, error: res };
  const { status, body } = res;
  if (status === 200) {
    if (body instanceof Blob) return { ok: true, blob: body };
    if (typeof body === "string" || body instanceof ArrayBuffer) return { ok: true, blob: new Blob([body]) };
    return { ok: false, error: { kind: "UNEXPECTED_RESPONSE", status } };
  }
  return { ok: false, error: status >= 400 ? problemOf(status, body) : { kind: "UNEXPECTED_RESPONSE", status } };
}

export type RunForm = { date: string; party: string; peti: string };
export type RunFormErrors = Partial<Record<keyof RunForm, string>>;

const WHOLE_FROM_ONE = /^[1-9]\d*$/;

export function validateRunForm(form: RunForm): { ok: true; body: RunAllotmentBody } | { ok: false; errors: RunFormErrors } {
  const errors: RunFormErrors = {};
  const date = form.date.trim();
  const party = form.party.trim();
  const peti = form.peti.trim();
  if (!/^\d{4}-\d{2}-\d{2}$/.test(date)) errors.date = "Choose a date.";
  if (!WHOLE_FROM_ONE.test(party) || !Number.isSafeInteger(Number(party))) {
    errors.party = "Party id must be a whole number of 1 or more.";
  }
  if (!WHOLE_FROM_ONE.test(peti) || !Number.isSafeInteger(Number(peti))) {
    errors.peti = "Peti must be a whole number of 1 or more.";
  }
  if (Object.keys(errors).length > 0) return { ok: false, errors };
  return { ok: true, body: { date, party: Number(party), peti: Number(peti) } };
}

/** Name and size only; the sheet itself is never opened. */
export function checkUpload(file: File): AllotmentError | null {
  if (!file.name.toLowerCase().endsWith(".xlsx")) return { kind: "VALIDATION", message: "Choose an .xlsx file." };
  if (file.size > MAX_UPLOAD_BYTES) return { kind: "VALIDATION", message: "The file is over 10 MB." };
  return null;
}

export function newIdempotencyKey(): string {
  return crypto.randomUUID();
}

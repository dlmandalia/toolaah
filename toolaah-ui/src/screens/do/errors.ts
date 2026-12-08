/** The one error union for the DO screen, and the wrapper every client call goes through. */
import type { DocFileResult, DoWriteResult, Id, Problem } from "./port";
import { parseWarning, type DoWarningView } from "./warning";

export type DoError =
  | { kind: "PROBLEM"; status: number; code: Problem["code"]; detail?: string; trace_id: string }
  | { kind: "NETWORK" }
  | { kind: "VIEW_SHAPE"; message: string }
  | { kind: "UNEXPECTED_RESPONSE" };

export type Outcome<T> = { ok: true; value: T } | { ok: false; error: DoError };

/** `warning` is the answer's optional non-blocking DO check warning (CR-087, CR-107), or null. */
export type WriteDone = { kind: "SAVED"; id: Id; version: number; warning: DoWarningView | null } | { kind: "IN_PROGRESS" };

type Obj = Record<string, unknown>;

export function isObj(v: unknown): v is Obj {
  return typeof v === "object" && v !== null && !Array.isArray(v);
}

export function isId(v: unknown): v is Id {
  return (typeof v === "number" && Number.isSafeInteger(v)) || (typeof v === "string" && /^\d+$/.test(v));
}

function toProblem(v: unknown): DoError | null {
  if (!isObj(v) || typeof v.status !== "number" || typeof v.code !== "string" || typeof v.trace_id !== "string") {
    return null;
  }
  const detail = typeof v.detail === "string" ? { detail: v.detail } : {};
  return { kind: "PROBLEM", status: v.status, code: v.code as Problem["code"], trace_id: v.trace_id, ...detail };
}

async function call<T>(run: () => Promise<unknown>, read: (answer: Obj) => T | null): Promise<Outcome<T>> {
  let answer: unknown;
  try {
    answer = await run();
  } catch {
    return { ok: false, error: { kind: "NETWORK" } };
  }
  if (!isObj(answer)) return { ok: false, error: { kind: "UNEXPECTED_RESPONSE" } };
  if ("error" in answer) return { ok: false, error: toProblem(answer.error) ?? { kind: "UNEXPECTED_RESPONSE" } };
  const value = read(answer);
  return value === null ? { ok: false, error: { kind: "UNEXPECTED_RESPONSE" } } : { ok: true, value };
}

function readWrite(answer: Obj): WriteDone | null {
  const data = answer.data;
  if (!isObj(data)) return null;
  if (answer.status === 202) return data.state === "IN_PROGRESS" ? { kind: "IN_PROGRESS" } : null;
  if (answer.status !== 200 && answer.status !== 201) return null;
  if (!isId(data.id) || !Number.isInteger(data.version) || (data.version as number) < 1) return null;
  const warning = data.warning === undefined ? null : parseWarning(data.warning);
  if (data.warning !== undefined && warning === null) return null;
  return { kind: "SAVED", id: data.id, version: data.version as number, warning };
}

export function callWrite(run: () => Promise<DoWriteResult>): Promise<Outcome<WriteDone>> {
  return call(run, readWrite);
}

export function callFile(run: () => Promise<DocFileResult>): Promise<Outcome<Blob>> {
  return call(run, (answer) => (answer.status === 200 && answer.data instanceof Blob ? answer.data : null));
}

const PROBLEM_MESSAGES: Partial<Record<Problem["code"], string>> = {
  UNAUTHORIZED: "Not allowed.",
  NOT_FOUND: "Not found.",
  BLOCKED_DO: "DO blocked",
  SERIES_CONFLICT: "Number already used",
  INTERNAL: "Server error. Try again.",
  BUSY: "Server busy. Try again shortly.",
  DEADLINE: "The server took too long. Try again.",
};

export function errorMessage(error: DoError): string {
  switch (error.kind) {
    case "PROBLEM":
      return PROBLEM_MESSAGES[error.code] ?? `Request failed (HTTP ${error.status}).`;
    case "NETWORK":
      return "Network error. Check the connection and try again.";
    case "VIEW_SHAPE":
      return "This DO view cannot be shown.";
    case "UNEXPECTED_RESPONSE":
      return "The server sent an answer this screen cannot read.";
  }
}

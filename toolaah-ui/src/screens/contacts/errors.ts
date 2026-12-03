/** Maps a failed write to a typed result keyed on the problem `code` (04-lld budgets row M32). */
import type { Problem } from "./client";

export type WriteError =
  | { kind: "VERSION_STALE" }
  | { kind: "VALIDATION"; fields: string[] }
  | { kind: "RETRY" };

function isProblem(e: unknown): e is Problem {
  return typeof e === "object" && e !== null && typeof (e as { code?: unknown }).code === "string";
}

export function toWriteError(e: unknown): WriteError {
  if (!isProblem(e)) return { kind: "RETRY" };
  switch (e.code) {
    case "VERSION_STALE":
      return { kind: "VERSION_STALE" };
    case "VALIDATION":
      return { kind: "VALIDATION", fields: (e.fields ?? []).map((f) => f.path.replace(/^\/+/, "")) };
    default:
      return { kind: "RETRY" };
  }
}

export function messageFor(err: WriteError): string {
  switch (err.kind) {
    case "VERSION_STALE":
      return "This party changed elsewhere. Reload it before saving again.";
    case "VALIDATION":
      return "Some values were not accepted. Check the marked fields.";
    case "RETRY":
      return "Could not save. Please try again.";
  }
}

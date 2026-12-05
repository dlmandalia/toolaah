/** Display helpers of the notes screens. Values are shown as the API gives them; nothing is computed. */
import type { ApiError, Note } from "./types";

const GROUPING = new Intl.NumberFormat("en-IN");

/** The whole-rupee amount with `en-IN` digit grouping only (`35455` -> `35,455`). */
export function rupees(amount: string): string {
  return /^-?\d+$/.test(amount) ? GROUPING.format(BigInt(amount)) : amount;
}

/** A nullable value, or a dash. */
export function shown(value: string | number | null): string {
  return value === null ? "—" : String(value);
}

/** ISSUED is the live document; SUPERSEDED and CANCELLED are flagged amber. */
export function badgeVariant(status: Note["status"]): "amber" | undefined {
  return status === "ISSUED" ? undefined : "amber";
}

/** The error state's text: the problem title, or `Network error`. */
export function errorText(error: ApiError): string {
  switch (error.kind) {
    case "problem":
      return error.problem.title;
    case "network":
      return "Network error";
    case "bad_response":
      return `Unexpected response (HTTP ${error.status})`;
  }
}

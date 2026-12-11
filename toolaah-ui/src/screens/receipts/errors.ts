/** The typed error set for the Receipts screen, and the problem `code` -> message map (04-lld budgets row M32). */
import type { Problem } from "../../api/gen";

export type ReceiptsError =
  | {
      kind: "VALIDATION";
      rows: number[];
      fields: { row: number | null; field: "trade_id" | "bar_no" | "weight" | "brand" | "declared_weight" }[];
    }
  | {
      kind: "PROBLEM";
      status: number;
      code: Problem["code"];
      detail?: string;
      fields: { path: string; rule: string }[];
      trace_id: string;
    }
  | { kind: "NETWORK" }
  | { kind: "RECEIVED_SHAPE"; reason: string }
  | { kind: "UNEXPECTED_RESPONSE"; status: number | null };

export function isProblem(v: unknown): v is Problem {
  if (typeof v !== "object" || v === null) return false;
  const p = v as Record<string, unknown>;
  const fieldsOk =
    p.fields === undefined ||
    (Array.isArray(p.fields) &&
      p.fields.every(
        (f: unknown) =>
          typeof f === "object" &&
          f !== null &&
          typeof (f as Record<string, unknown>).path === "string" &&
          typeof (f as Record<string, unknown>).rule === "string",
      ));
  return (
    typeof p.code === "string" &&
    typeof p.status === "number" &&
    typeof p.trace_id === "string" &&
    (p.detail === undefined || typeof p.detail === "string") &&
    fieldsOk
  );
}

const PROBLEM_MESSAGES: Partial<Record<Problem["code"], string>> = {
  WEIGHT_TOLERANCE: "Weight outside tolerance",
  BAR_ALLOCATED: "A bar is already allocated",
  NOT_FOUND: "Trade not found",
  UNAUTHORIZED: "This request was not accepted",
  INTERNAL: "Server error",
  BUSY: "Server busy",
  DEADLINE: "The server took too long",
};

export function messageFor(err: ReceiptsError): string {
  switch (err.kind) {
    case "VALIDATION":
      return "Fix the marked rows before saving.";
    case "PROBLEM":
      return PROBLEM_MESSAGES[err.code] ?? "Could not save the receipt";
    case "NETWORK":
      return "Could not reach the server";
    case "RECEIVED_SHAPE":
      return "Received bars could not be shown";
    case "UNEXPECTED_RESPONSE":
      return "Unexpected answer from the server";
  }
}

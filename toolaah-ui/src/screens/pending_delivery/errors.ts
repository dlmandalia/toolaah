/** Error codes of GET /reports/pending-delivery (04-lld/00-error-codes-2.md). */
export const STATEMENT_TIMEOUT = 3007;
export const PENDING_DELIVERY_PARAM = 2026;
export const PENDING_DELIVERY_ACTOR = 2027;

export type PendingDeliveryError =
  | { kind: "http"; status: number; code: number }
  | { kind: "network" }
  | { kind: "parse" };

/** `code_num` of a Problem body, falling back to the HTTP status. */
export function problemCode(status: number, body: unknown): number {
  if (typeof body === "object" && body !== null && "code_num" in body) {
    const code = (body as { code_num: unknown }).code_num;
    if (typeof code === "number" && Number.isSafeInteger(code)) return code;
  }
  return status;
}

const CODE_MESSAGES: Record<number, string> = {
  [STATEMENT_TIMEOUT]: "The report is busy right now. Try again in a moment.",
  [PENDING_DELIVERY_PARAM]: "This report takes no date or party options.",
  [PENDING_DELIVERY_ACTOR]: "You are not allowed to see this report.",
};

export function errorMessage(error: PendingDeliveryError): string {
  switch (error.kind) {
    case "http":
      return CODE_MESSAGES[error.code] ?? `Could not load the report (HTTP ${error.status}). Try again.`;
    case "network":
      return "Network error. Check the connection and try again.";
    case "parse":
      return "The server sent a report this screen cannot read.";
  }
}

/** 2026 and 2027 do not change on a retry; everything else may. */
export function canRetry(error: PendingDeliveryError): boolean {
  return !(error.kind === "http" && (error.code === PENDING_DELIVERY_PARAM || error.code === PENDING_DELIVERY_ACTOR));
}

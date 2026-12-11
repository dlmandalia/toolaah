/** Maps a failed port call to a typed error and a fixed message. Raw bodies are never shown. */
export type RetryCode = "BUSY" | "DEADLINE" | "INTERNAL" | "IN_PROGRESS";

export type SettingsError =
  | { kind: "VERSION_STALE"; message: string }
  | { kind: "VALIDATION"; message: string }
  | { kind: "RETRY"; code: RetryCode; message: string }
  | { kind: "OTHER"; message: string };

const RETRY_MESSAGES: Record<RetryCode, string> = {
  BUSY: "The server is busy. Press Retry to try again.",
  DEADLINE: "The server took too long to answer. Press Retry to try again.",
  INTERNAL: "The server hit an internal error. Press Retry to try again.",
  IN_PROGRESS: "This save is still being processed. Press Retry to check again.",
};

export const VERSION_STALE_MESSAGE =
  "Someone else changed this value. The current value is shown; your unsaved order is kept.";
export const VALIDATION_MESSAGE = "The server did not accept this input. Check it and try again.";

function problemCode(body: unknown): string | null {
  if (typeof body === "object" && body !== null && "code" in body) {
    const code = (body as { code: unknown }).code;
    return typeof code === "string" ? code : null;
  }
  return null;
}

function retry(code: RetryCode): SettingsError {
  return { kind: "RETRY", code, message: RETRY_MESSAGES[code] };
}

export function mapError(status: number, body: unknown): SettingsError {
  if (status === 202) return retry("IN_PROGRESS");
  const code = problemCode(body);
  switch (code) {
    case "VERSION_STALE":
      return { kind: "VERSION_STALE", message: VERSION_STALE_MESSAGE };
    case "VALIDATION":
      return { kind: "VALIDATION", message: VALIDATION_MESSAGE };
    case "BUSY":
    case "DEADLINE":
    case "INTERNAL":
      return retry(code);
  }
  return { kind: "OTHER", message: `The request failed (status ${status}${code ? `, ${code}` : ""}).` };
}

/** A rejected port promise (network or adapter failure) is treated as retryable. */
export function mapRejection(): SettingsError {
  return retry("INTERNAL");
}

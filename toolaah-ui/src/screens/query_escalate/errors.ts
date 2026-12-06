/** The one error union for the escalate screen, and the wrapper every client call goes through. */
import type { Answer, Problem } from "./port";

export type EscalateError = { kind: "PROBLEM"; problem: Problem } | { kind: "NETWORK" } | { kind: "UNEXPECTED_RESPONSE" };

export type Outcome<T> = { ok: true; value: T } | { ok: false; error: EscalateError };

export async function call<T>(run: () => Promise<Answer<T>>, read: (data: unknown) => T | null): Promise<Outcome<T>> {
  let answer: Answer<T>;
  try {
    answer = await run();
  } catch {
    return { ok: false, error: { kind: "NETWORK" } };
  }
  if ("error" in answer) return { ok: false, error: { kind: "PROBLEM", problem: answer.error } };
  if (answer.status !== 200) return { ok: false, error: { kind: "UNEXPECTED_RESPONSE" } };
  const value = read(answer.data);
  return value === null ? { ok: false, error: { kind: "UNEXPECTED_RESPONSE" } } : { ok: true, value };
}

/** By `code_num`: 2021 QUERY_ESCALATE_STATE and the shared codes. */
const MESSAGES: Record<number, string> = {
  2021: "This query is no longer open.",
  1003: "Query not found.",
  3001: "Server cannot confirm the write. Try again.",
  3004: "Server busy. Try again shortly.",
  9001: "Server error. Try again.",
};

export function errorMessage(error: EscalateError): string {
  switch (error.kind) {
    case "PROBLEM":
      return MESSAGES[error.problem.code_num] ?? `Request failed (HTTP ${error.problem.status}).`;
    case "NETWORK":
      return "Network error. Check the connection and try again.";
    case "UNEXPECTED_RESPONSE":
      return "The server sent an answer this screen cannot read.";
  }
}

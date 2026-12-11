/** The one error union for the held-posts screen, and the wrapper every client call goes through. */
import type { Answer, Problem } from "./port";

export type HeldError = { kind: "PROBLEM"; problem: Problem } | { kind: "NETWORK" } | { kind: "UNEXPECTED_RESPONSE" };

export type Outcome<T> = { ok: true; value: T } | { ok: false; error: HeldError };

export async function call<T>(run: () => Promise<Answer<T>>): Promise<Outcome<T>> {
  let answer: Answer<T>;
  try {
    answer = await run();
  } catch {
    return { ok: false, error: { kind: "NETWORK" } };
  }
  if ("error" in answer) return { ok: false, error: { kind: "PROBLEM", problem: answer.error } };
  if (answer.status !== 200) return { ok: false, error: { kind: "UNEXPECTED_RESPONSE" } };
  return { ok: true, value: answer.data };
}

/** By `code_num`: 2014 BOOKING_POST_STATE, 2016 CLERK_SEEN_REQUIRED, 2001 VERSION_STALE and the shared codes. */
const MESSAGES: Record<number, string> = {
  2014: "State changed, list refreshed.",
  2016: "Confirm it was seen in the LKS group first.",
  2001: "This post changed since the list was read; list refreshed.",
  1003: "This post no longer exists; list refreshed.",
  3001: "Server cannot confirm the write. Try again.",
  3004: "Server busy. Try again shortly.",
  9001: "Server error. Try again.",
};

export function errorMessage(error: HeldError): string {
  switch (error.kind) {
    case "PROBLEM":
      return MESSAGES[error.problem.code_num] ?? `Request failed (HTTP ${error.problem.status}).`;
    case "NETWORK":
      return "Network error. Check the connection and try again.";
    case "UNEXPECTED_RESPONSE":
      return "The server sent an answer this screen cannot read.";
  }
}

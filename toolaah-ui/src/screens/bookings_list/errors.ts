import type { components } from "../../api/gen";

type ProblemCode = components["schemas"]["Problem"]["code"];

export type BookingsError =
  | { kind: "http"; status: number; code: ProblemCode | null }
  | { kind: "network"; message: string }
  | { kind: "parse"; message: string };

const CODE_MESSAGES: Partial<Record<ProblemCode, string>> = {
  INTERNAL: "Server error. Try again.",
  BUSY: "Server busy. Try again shortly.",
  DEADLINE: "The server took too long. Try again.",
};

export function errorMessage(error: BookingsError): string {
  switch (error.kind) {
    case "http":
      return (error.code && CODE_MESSAGES[error.code]) || `Request failed (HTTP ${error.status}).`;
    case "network":
      return "Network error. Check the connection and try again.";
    case "parse":
      return "The server sent a booking this screen cannot read.";
  }
}

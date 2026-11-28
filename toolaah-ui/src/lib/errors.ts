/** Closed set of failure codes raised by the display helpers. */
export type LibErrorCode =
  | "INVALID_INTEGER"
  | "OUT_OF_RANGE"
  | "INVALID_DESCRIPTOR"
  | "UNIT_MISMATCH"
  | "INVALID_BASIS"
  | "UNKNOWN_PRICING_TYPE";

/** The only error thrown from `src/lib/`; `code` says which check failed. */
export class LibError extends Error {
  readonly code: LibErrorCode;

  constructor(code: LibErrorCode, message: string) {
    super(message);
    this.name = "LibError";
    this.code = code;
  }
}

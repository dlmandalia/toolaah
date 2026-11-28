import type { Problem } from "../../api/gen";

export const STALE_MESSAGE = "This booking was changed elsewhere. Reload to see the latest version.";
export const REJECTED_MESSAGE = "The save did not complete. Your changes are kept; try again.";

// problem+json code -> message (contracts/errors.toml). Unlisted codes show problem.title.
const MESSAGES: Partial<Record<Problem["code"], string>> = {
  VALIDATION: "Some values were rejected. Check the marked fields.",
  AMBIGUOUS: "The booking reads two ways. A question was opened; nothing was saved.",
  NOT_FOUND: "This booking no longer exists.",
  PRECONDITION_REQUIRED: "The save was sent without a version. Reload and try again.",
  VERSION_STALE: STALE_MESSAGE,
  DUPLICATE_HELD: "A matching booking already exists. It is held for review; nothing was saved.",
  RELEASED_LOCKED:
    "Released delivery rows lock this change: the quantity cannot go below what was delivered and the party cannot change.",
  QUORUM_LOST: "The server cannot confirm saves right now. Try again shortly.",
  DEADLINE: "The save timed out before it started. Try again.",
  BUSY: "The server is busy. Try again shortly.",
};

export function problemMessage(problem: Problem): string {
  return MESSAGES[problem.code] ?? problem.title;
}

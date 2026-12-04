/**
 * 409 handling for the UI (M32, 04-lld/02-w2-wiring.md §3). A 2001 VERSION_STALE save is never resent
 * as is: the trade is read again, the caller gets a field diff (mine / theirs) and sends a new save
 * only when the user has picked. 2002 / 2003 / 2005 map to the problem title and an action; they are
 * never retried. All calls go through `client.ts`.
 */
import type { ApiClient, ApiOk, ApiResult, ProblemError } from "./client";
import type { Trade, TradePatch } from "./gen";

type PatchField = keyof TradePatch;

/** One patched field whose server value differs from the value the user tried to save. */
export type FieldConflict = {
  [K in PatchField]: { field: K; mine: TradePatch[K]; theirs: K extends keyof Trade ? Trade[K] : never };
}[PatchField];

/** The user's pick per conflicting field. A field without a pick keeps the user's value. */
export type Choices = Partial<Record<PatchField, "mine" | "theirs">>;

export interface StaleConflict {
  kind: "conflict";
  /** The trade as the server has it now; its ETag is recorded for the resend. */
  trade: Trade;
  fields: FieldConflict[];
  /** Sends the resolved patch as a new user action: new `If-Match`, new `Idempotency-Key`. */
  resolve(choices: Choices): Promise<ApiResult<Trade>>;
}

/** The re-read did not return the trade, or `error` was not a 2001. */
export type StaleFailure = Exclude<ApiResult<Trade>, ApiOk<Trade>> | ProblemError;

function canonical(value: unknown): string {
  if (typeof value !== "object" || value === null) return JSON.stringify(value) ?? "undefined";
  const entries = Object.entries(value as Record<string, unknown>).sort(([a], [b]) => (a < b ? -1 : 1));
  return `{${entries.map(([k, v]) => `${JSON.stringify(k)}:${canonical(v)}`).join(",")}}`;
}

/**
 * Handles a 409 / 2001 VERSION_STALE from `patchTrade(tradeId, patch)`: reads the trade again and
 * returns the diff plus a `resolve` that sends the new save. Sends nothing else. Returns `error`
 * unchanged when it is not a 2001, and the re-read's result when that is not the trade.
 */
export async function onVersionStale(
  client: ApiClient,
  error: ProblemError,
  tradeId: number,
  patch: TradePatch,
): Promise<StaleConflict | StaleFailure> {
  if (error.problem.code_num !== 2001) return error;
  const current = await client.getTrade(tradeId);
  if (current.kind !== "ok") return current;
  const trade = current.body;

  const fields: FieldConflict[] = [];
  for (const field of Object.keys(patch) as PatchField[]) {
    const mine = patch[field];
    const theirs = trade[field];
    if (canonical(mine) !== canonical(theirs)) fields.push({ field, mine, theirs } as FieldConflict);
  }

  return {
    kind: "conflict",
    trade,
    fields,
    resolve(choices) {
      const resolved: Record<string, unknown> = { ...patch };
      for (const { field, theirs } of fields) {
        if (choices[field] !== "theirs") continue;
        if (theirs === undefined) delete resolved[field];
        else resolved[field] = theirs;
      }
      return client.patchTrade(tradeId, resolved as TradePatch);
    },
  };
}

/** What the user should do about a 2002 / 2003 / 2005. Machine identifiers; screens own the wording. */
export type ConflictAction = { title: string } & (
  | { action: "review_ask"; ask_id: string | undefined }
  | { action: "pick_other_bar" }
  | { action: "revise_edit" }
);

/**
 * Maps 2002 DUPLICATE_HELD to `review_ask` (with the opened `ask_id`), 2003 BAR_ALLOCATED to
 * `pick_other_bar` and 2005 RELEASED_LOCKED to `revise_edit`, each with the problem `title`.
 * Returns null for any other error. Sends no request.
 */
export function conflictAction(error: ProblemError): ConflictAction | null {
  const { title, ask_id } = error.problem;
  switch (error.problem.code_num) {
    case 2002:
      return { title, action: "review_ask", ask_id };
    case 2003:
      return { title, action: "pick_other_bar" };
    case 2005:
      return { title, action: "revise_edit" };
    default:
      return null;
  }
}

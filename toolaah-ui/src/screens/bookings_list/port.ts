import type { components, operations } from "../../api/gen";

type Problem = components["schemas"]["Problem"];
type PendingOp = operations["getPending"];
type StatusOp = operations["getStatus"];

export type PendingQuery = NonNullable<PendingOp["parameters"]["query"]>;
export type StatusQuery = NonNullable<StatusOp["parameters"]["query"]>;

/** Contract error statuses of the two reads (500 INTERNAL, 503 BUSY, 504 DEADLINE). */
export type ReadErrorStatus = Exclude<keyof PendingOp["responses"], 200> | Exclude<keyof StatusOp["responses"], 200>;

type PageBody = PendingOp["responses"][200]["content"]["application/json"];

/** The contract leaves page items open (generated as `Record<string, never>`), so items are parsed from `unknown`. */
export type ReadPage = Omit<PageBody, "items"> & { items: unknown[] };

export type ReadResult = { status: 200; data: ReadPage } | { status: ReadErrorStatus; error: Problem };

/** The two generated read operations this screen may call. A network failure rejects the promise. */
export interface BookingsReadClient {
  getPending(query: PendingQuery): Promise<ReadResult>;
  getStatus(query: StatusQuery): Promise<ReadResult>;
}

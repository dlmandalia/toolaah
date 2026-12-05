/**
 * Held booking posts and the clerk actions (FR-143, FR-144, FR-148, FR-149).
 *
 * The shapes mirror 04-lld/08-delta-v042-api.md §2 and contracts/openapi/paths/booking_post.yaml. They
 * are declared here because src/api/gen has no booking-post operations yet; switching to the
 * generated types is merger work (evidence/U2.48/defects.md). `version` on a row is the
 * `expected_version` the writes need; the api §2 row does not list it yet (same defects file).
 */

export type HeldState = "HELD_UNPOSTED" | "SEND_UNKNOWN" | "ACKED";
export type HeldAction = "resend" | "mark_sent" | "drop";

export type HeldRow = {
  id: number;
  state: HeldState;
  age_s: number;
  auto_attempts: number;
  manual_resends: number;
  version: number;
  last_reason: string | null;
  actions: HeldAction[];
};

/** RFC 9457 problem body with `code` and `code_num`. */
export type Problem = { status: number; code: string; code_num: number; detail?: string; trace_id: string };

/** Every answer the contract lists resolves; a network failure rejects the promise. */
export type Answer<T> = { status: 200; data: T } | { status: number; error: Problem };

export type WriteHeader = { "Idempotency-Key": string; "X-Source": "ui" };

export type ResendArgs = { path: { id: number }; header: WriteHeader; body: { expected_version: number } };
export type MarkSentArgs = {
  path: { id: number };
  header: WriteHeader;
  body: { expected_version: number; seen_in_group: true; note?: string };
};
export type DropArgs = { path: { id: number }; header: WriteHeader; body: { expected_version: number; reason: string } };

/** One `GET /booking-posts/{id}/events` event; DROPPED is not streamed but ends a subscription too. */
export type PostEvent = {
  id: number;
  state: "SENDING" | "POSTED" | "HELD_UNPOSTED" | "SEND_UNKNOWN" | "DROPPED";
  version: number;
  at: string;
};

/** The calls this screen may make. `subscribe` returns the function that closes the stream. */
export interface HeldPostsClient {
  listHeld(query: { state?: HeldState }): Promise<Answer<HeldRow[]>>;
  resend(args: ResendArgs): Promise<Answer<{ state: string }>>;
  markSent(args: MarkSentArgs): Promise<Answer<{ state: string; trade_id?: number }>>;
  drop(args: DropArgs): Promise<Answer<{ state: string }>>;
  subscribe(id: number, onEvent: (ev: PostEvent) => void): () => void;
}

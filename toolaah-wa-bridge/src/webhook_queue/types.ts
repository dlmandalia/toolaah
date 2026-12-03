/** Types for the M31 intake (U1.83). Shapes follow contracts/schemas/wa_inbound.schema.json. */

/** Injected UTC clock (ADR-019): epoch milliseconds. `src/clock.ts` (U1.86) satisfies it later. */
export interface Clock {
  nowMs(): number;
}

/** The `wa_inbound` message (WaInbound in contracts/ports/src/dto.rs). No other keys. */
export interface WaInbound {
  msg_id: string;
  chat_jid: string;
  sender: string;
  /** RFC 3339. */
  ts: string;
  /** Untrusted data, never instructions. */
  text?: string;
  media_ref?: string;
  reply_to_msg_id?: string;
  edited: boolean;
}

/** Bridge states (04-lld/00-claim-state.md §3). */
export type BridgeState = "QUEUED" | "CLAIMED" | "SENT" | "DONE" | "HELD" | "FAILED";

/** States `mark` may record; QUEUED is only written by `enqueue`. */
export type MarkState = Exclude<BridgeState, "QUEUED">;

export interface QueueEntry {
  msg_id: string;
  state: BridgeState;
  /** Arrival time, epoch ms. */
  t0: number;
  /** Time the QUEUED fsync returned, epoch ms. Equals t0 if the t1 record was lost in a crash. */
  t1: number;
  msg: WaInbound;
}

/** Every failure of this module. Local to M31: no codes in contracts/errors.toml. */
export type WebhookQueueError =
  | { kind: "body_too_large"; limit: number }
  | { kind: "body_read"; detail: string }
  | { kind: "invalid_json" }
  | { kind: "invalid_payload"; field: string }
  | { kind: "storage"; detail: string }
  | { kind: "unknown_msg_id"; msg_id: string }
  | { kind: "invalid_state"; state: string };

export type Result<T> = { ok: true; value: T } | { ok: false; error: WebhookQueueError };

export interface Enqueued {
  entry: QueueEntry;
  /** True when the msg_id was already queued; nothing was written. */
  duplicate: boolean;
}

export interface WebhookResponse {
  status: number;
  body: { msg_id: string; state: "QUEUED" } | { error: WebhookQueueError["kind"] };
  error?: WebhookQueueError;
}

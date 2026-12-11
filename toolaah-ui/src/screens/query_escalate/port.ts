/**
 * Escalate an open query to Dipen and list the UI banners (FR-150, FR-151, FR-2).
 *
 * The shapes mirror 04-lld/09-delta-v048-api.md §1 and contracts/openapi/paths/query_escalate.yaml. They
 * are declared here because src/api/gen has no escalate or banner operations yet (paths/query_escalate.yaml
 * is not referenced from core-v1.yaml); switching to the generated types is merger work
 * (evidence/U2.53/defects.md). The actor is the structured FR-2 UI actor `{user, device_id}` (same defects
 * file). There is no resend call for this kind (R3-3).
 */

/** The declared UI user name and device id (FR-2). */
export type UiActor = { user: string; device_id: string };

/** RFC 9457 problem body with `code` and `code_num`. */
export type Problem = { status: number; code: string; code_num: number; detail?: string; trace_id: string };

/** Every answer the contract lists resolves; a network failure rejects the promise. */
export type Answer<T> = { status: 200; data: T } | { status: number; error: Problem };

export type WriteHeader = { "Idempotency-Key": string; "X-Source": "ui" };

/** `ask.state` (contracts/sql/0207_dest_jid_banner.sql). */
export type AskState = "OPEN" | "ANSWERED" | "EXPIRED" | "ESCALATED";

/** `POST /v1/asks/{id}/escalate`; `id` is the ask id. */
export type EscalateArgs = { path: { id: number }; header: WriteHeader; body: { actor: UiActor } };

/** 200 on the escalate and on its NFR-17 replay. */
export type Escalated = { ask: "ESCALATED"; banner_id: number; outbox_id: number };

/** One `GET /v1/banners` item. */
export type Banner = { ask_id: number; at: string; actor: string };

export type BannerPage = { items: Banner[]; next_cursor?: string };

/** The calls this screen may make. */
export interface QueryEscalateClient {
  escalateAsk(args: EscalateArgs): Promise<Answer<Escalated>>;
  listBanners(query: { cursor?: string }): Promise<Answer<BannerPage>>;
}

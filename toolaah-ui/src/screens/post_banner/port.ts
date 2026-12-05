/**
 * Booking-post alert counts for the banners (FR-144, FR-147; G7-8).
 *
 * The shape mirrors `GET /v1/booking-posts/alerts` in 04-lld/08-delta-v042-api.md §2 and
 * contracts/openapi/paths/booking_post.yaml. It is declared here because src/api/gen has no
 * booking-post operations yet (evidence/U2.48/defects.md).
 */

export type Alerts = { held: number; send_unknown: number; unhanded_60s: number; oldest_age_s: number };

/** RFC 9457 problem body with `code` and `code_num`. */
export type Problem = { status: number; code: string; code_num: number; detail?: string; trace_id: string };

export type AlertsAnswer = { status: 200; data: Alerts } | { status: number; error: Problem };

/** The calls this banner may make. `onEvent` fires on any booking-post event and returns its unsubscribe. */
export interface PostBannerClient {
  alerts(): Promise<AlertsAnswer>;
  onEvent(cb: () => void): () => void;
}

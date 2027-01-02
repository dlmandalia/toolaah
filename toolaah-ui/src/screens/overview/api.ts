/**
 * Live loaders of the Overview (CR-220): `GET /v1/status` and `GET /v1/pending` through the UI API client
 * only (`src/api/client.ts`). GETs only. `client.get` takes no query, so `get` is widened to a string path
 * here, as in `screens/dashboard/api.ts`. The platform `fetch` is looked up on each call.
 */
import { createApiClient, type ApiResult } from "../../api/client";
import type { GetPage, OverviewPort } from "./call";

type UntypedGet = (path: string, params: Record<string, never>) => Promise<ApiResult<unknown>>;

const client = createApiClient((url, init) => fetch(url, init));

/** A one-page GET loader for an open-object read (also used by the CR-221 screens, `screens/desk/api.ts`). */
export function pageLoader(path: "/status" | "/pending" | "/events"): GetPage {
  return async ({ cursor, limit }) => {
    const query = new URLSearchParams({ limit: String(limit) });
    if (cursor !== undefined) query.set("cursor", cursor);
    const result = await (client.get as unknown as UntypedGet)(`${path}?${query.toString()}`, {});
    switch (result.kind) {
      case "ok":
        return { status: result.status, body: result.body };
      case "problem":
        return { status: result.status, body: result.problem };
      case "bad_response":
        return { status: result.status, body: undefined };
      case "in_progress":
        return { status: 202, body: result.body };
      case "network":
        // `callPage` reports a rejected loader as NETWORK.
        throw result.error;
    }
  };
}

export const getStatus: GetPage = pageLoader("/status");
export const getPending: GetPage = pageLoader("/pending");

export const overviewPort: OverviewPort = { getStatus, getPending };

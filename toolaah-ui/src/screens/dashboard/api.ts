/**
 * Live loader of the dashboard screen (CR-207): `GET /v1/dashboard` through the UI API client only
 * (`src/api/client.ts`). `client.get` takes no query, so `get` is widened to a string path here, as in
 * `screens/notes/api.ts`. The platform `fetch` is looked up on each call, so a test stub set later is used.
 */
import { createApiClient, type ApiResult } from "../../api/client";
import type { GetDashboard } from "./call";

type UntypedGet = (path: string, params: Record<string, never>) => Promise<ApiResult<unknown>>;

const client = createApiClient((url, init) => fetch(url, init));

export const getDashboard: GetDashboard = async ({ cursor, limit }) => {
  const query = new URLSearchParams({ limit: String(limit) });
  if (cursor !== undefined) query.set("cursor", cursor);
  const result = await (client.get as unknown as UntypedGet)(`/dashboard?${query.toString()}`, {});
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
      // `callDashboard` reports a rejected loader as NETWORK.
      throw result.error;
  }
};

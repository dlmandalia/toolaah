import { parseDashboardPage, type DashboardPage, type ResultShapeError } from "./parse";

export type GetDashboardReq = { cursor?: string; limit: number };
export type GetDashboard = (req: GetDashboardReq) => Promise<{ status: number; body: unknown }>;

export type DashboardError =
  | { kind: "PROBLEM"; status: 500 | 503 | 504; code: string; detail?: string; trace_id: string }
  | { kind: "NETWORK" }
  | ResultShapeError
  | { kind: "UNEXPECTED_RESPONSE"; status: number };

export type CallResult = { ok: true; page: DashboardPage } | { ok: false; error: DashboardError };

function isProblemStatus(status: number): status is 500 | 503 | 504 {
  return status === 500 || status === 503 || status === 504;
}

/** The only path to `getDashboard`: maps every outcome to a page or a typed error. */
export async function callDashboard(getDashboard: GetDashboard, req: GetDashboardReq): Promise<CallResult> {
  let res: { status: number; body: unknown };
  try {
    res = await getDashboard(req);
  } catch {
    return { ok: false, error: { kind: "NETWORK" } };
  }
  const { status, body } = res;
  if (status === 200) return parseDashboardPage(body);
  if (isProblemStatus(status)) {
    if (
      typeof body === "object" &&
      body !== null &&
      "code" in body &&
      typeof body.code === "string" &&
      "trace_id" in body &&
      typeof body.trace_id === "string"
    ) {
      const detail = "detail" in body && typeof body.detail === "string" ? body.detail : undefined;
      return {
        ok: false,
        error: {
          kind: "PROBLEM",
          status,
          code: body.code,
          trace_id: body.trace_id,
          ...(detail === undefined ? {} : { detail }),
        },
      };
    }
  }
  return { ok: false, error: { kind: "UNEXPECTED_RESPONSE", status } };
}

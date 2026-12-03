import { mapError, mapRejection, type SettingsError } from "./errors";
import type { PortResult } from "./port";

export type ReadOutcome<T> = { ok: true; data: T } | { ok: false; status: number; error: SettingsError };

/** Awaits a port read; failures and rejections become typed errors, never throws. */
export async function read<T>(call: () => Promise<PortResult<T>>): Promise<ReadOutcome<T>> {
  try {
    const res = await call();
    return res.ok ? { ok: true, data: res.data } : { ok: false, status: res.status, error: mapError(res.status, res.body) };
  } catch {
    return { ok: false, status: 0, error: mapRejection() };
  }
}

export type Loaded<T> =
  | { state: "loading" }
  | { state: "loaded"; data: T }
  | { state: "error"; message: string };

export function loadFailed(what: string, error: SettingsError): Loaded<never> {
  return { state: "error", message: `Could not load ${what}. ${error.message}` };
}

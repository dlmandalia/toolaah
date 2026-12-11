import { useCallback, useRef, useState } from "react";
import { mapError, mapRejection, type SettingsError } from "./errors";
import { newIdempotencyKey, type PortResult } from "./port";

export type WriteOutcome<T> = { ok: true; data: T } | { ok: false; error: SettingsError };

/**
 * One in-flight write per panel. A fresh Idempotency-Key per user save; a retry after a retryable
 * error reuses the failed attempt's key. Port rejections never escape as throws.
 */
export function useWrite() {
  const inFlight = useRef(false);
  const lastKey = useRef<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<SettingsError | null>(null);

  const run = useCallback(
    async <T>(
      call: (key: string) => Promise<PortResult<T>>,
      retry = false,
    ): Promise<WriteOutcome<T> | null> => {
      if (inFlight.current) return null;
      inFlight.current = true;
      const key = retry && lastKey.current ? lastKey.current : newIdempotencyKey();
      lastKey.current = key;
      setSaving(true);
      setError(null);
      let outcome: WriteOutcome<T>;
      try {
        const res = await call(key);
        outcome = res.ok ? { ok: true, data: res.data } : { ok: false, error: mapError(res.status, res.body) };
      } catch {
        outcome = { ok: false, error: mapRejection() };
      }
      inFlight.current = false;
      if (outcome.ok || outcome.error.kind !== "RETRY") lastKey.current = null;
      setSaving(false);
      setError(outcome.ok ? null : outcome.error);
      return outcome;
    },
    [],
  );

  const clearError = useCallback(() => setError(null), []);

  return { run, saving, error, clearError };
}

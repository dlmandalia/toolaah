/**
 * M31 start-up transport guard (U2.49; 04-lld/08-delta-v042-budgets.md §4, W6). Run once at
 * start-up: production must use GOWA, and non-production must hold no GOWA credentials.
 * Pure: no I/O, no logging, and a refusal never carries a credential value.
 */

export type Result<T, E> = { ok: true; value: T } | { ok: false; error: E };
export type TransportRefusal = 'ProdFakeTransport' | 'NonProdGowaCredentials';

export function checkTransport(cfg: {
  production: boolean;
  transport: 'gowa' | 'fake';
  gowa_credentials?: Record<string, string | undefined>;
}): Result<void, TransportRefusal> {
  if (cfg.production) {
    return cfg.transport === 'fake' ? { ok: false, error: 'ProdFakeTransport' } : { ok: true, value: undefined };
  }
  const hasCredential = Object.values(cfg.gowa_credentials ?? {}).some((v) => v !== undefined && v.length > 0);
  return hasCredential ? { ok: false, error: 'NonProdGowaCredentials' } : { ok: true, value: undefined };
}

/**
 * The production entry's config (CR-209): the `[wa]` table of `site.toml`
 * (contracts/schemas/site.schema.json). Pure: TOML text in, a typed `WaConfig` or a typed error
 * out. Every other table is ignored; core and the deploy checker validate those. No environment
 * variable is read (ADR-014).
 *
 * `core_url`, `token_file`, `gowa_url` and `queue_dir` are required non-empty strings, and the two
 * URLs hold no `user:pass@`. Any other key in `[wa]` is an error. `outboundEnabled` is true only
 * for the TOML boolean `true`; a missing key or any other value leaves sends off (FR-41). An error
 * names the key and the rule, never a value.
 */
import { parse } from 'smol-toml';

export interface WaConfig {
  coreUrl: string;
  tokenFile: string;
  gowaUrl: string;
  queueDir: string;
  outboundEnabled: boolean;
}

export type WaConfigRule = 'required' | 'type' | 'min_length' | 'no_credentials' | 'unknown_key';

export type WaConfigError = { kind: 'invalid_toml' } | { kind: 'field'; key: string; rule: WaConfigRule };

export type WaConfigResult = { ok: true; value: WaConfig } | { ok: false; error: WaConfigError };

const STRINGS = ['core_url', 'token_file', 'gowa_url', 'queue_dir'] as const;
const KEYS: readonly string[] = [...STRINGS, 'outbound_enabled'];
/** The schema's `not: {pattern}` on URLs. */
const CREDENTIALS = /:\/\/[^/@]*:[^/@]*@/;

const field = (key: string, rule: WaConfigRule): WaConfigResult => ({ ok: false, error: { kind: 'field', key, rule } });

const isTable = (v: unknown): v is Record<string, unknown> =>
  typeof v === 'object' && v !== null && !Array.isArray(v) && !(v instanceof Date);

export function prodConfig(text: string): WaConfigResult {
  let doc: Record<string, unknown>;
  try {
    doc = parse(text);
  } catch {
    // The parser's message quotes the source, so it is dropped.
    return { ok: false, error: { kind: 'invalid_toml' } };
  }
  const wa = doc.wa;
  if (wa === undefined) return field('wa', 'required');
  if (!isTable(wa)) return field('wa', 'type');
  const unknown = Object.keys(wa).find((k) => !KEYS.includes(k));
  if (unknown !== undefined) return field(`wa.${unknown}`, 'unknown_key');
  const values: Record<string, string> = {};
  for (const key of STRINGS) {
    const v = wa[key];
    if (v === undefined) return field(`wa.${key}`, 'required');
    if (typeof v !== 'string') return field(`wa.${key}`, 'type');
    if (v === '') return field(`wa.${key}`, 'min_length');
    if (key.endsWith('_url') && CREDENTIALS.test(v)) return field(`wa.${key}`, 'no_credentials');
    values[key] = v;
  }
  return {
    ok: true,
    value: {
      coreUrl: values.core_url,
      tokenFile: values.token_file,
      gowaUrl: values.gowa_url,
      queueDir: values.queue_dir,
      outboundEnabled: wa.outbound_enabled === true,
    },
  };
}

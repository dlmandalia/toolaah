// CR-209: `[wa]` from site.toml text. Errors name the key and the rule, never a value.
import assert from 'node:assert/strict';
import { test } from 'node:test';

import { prodConfig, type WaConfigError } from '../src/prod_config.ts';

const OTHER = `role = "wa"
site = "pc"

[db]
url = "postgresql://toolaah_app@toolaah-postgres:5432/toolaah"
password_file = "/run/secrets/pg_app_password"

[limits]
concurrency = 64
`;

const LINES = {
  core_url: 'core_url = "http://core-CR209-value:8080"',
  token_file: 'token_file = "/run/secrets/CR209-value-token"',
  gowa_url: 'gowa_url = "http://gowa-CR209-value:3000"',
  queue_dir: 'queue_dir = "/var/lib/CR209-value/waqueue"',
};

function site(wa: string[] = Object.values(LINES)): string {
  return `${OTHER}\n[wa]\n${wa.join('\n')}\n`;
}

function err(text: string): WaConfigError {
  const r = prodConfig(text);
  assert.equal(r.ok, false, `expected an error for:\n${text}`);
  if (r.ok) throw new Error('unreachable');
  assert.doesNotMatch(JSON.stringify(r.error), /CR209-value|tok-|u:p/, 'error holds a value');
  return r.error;
}

test('prod_config: a valid [wa] gives a typed WaConfig and ignores the other tables', () => {
  assert.deepEqual(prodConfig(site()), {
    ok: true,
    value: {
      coreUrl: 'http://core-CR209-value:8080',
      tokenFile: '/run/secrets/CR209-value-token',
      gowaUrl: 'http://gowa-CR209-value:3000',
      queueDir: '/var/lib/CR209-value/waqueue',
      outboundEnabled: false,
    },
  });
});

test('prod_config: each required key missing, empty or not a string is an error naming the key', () => {
  for (const key of Object.keys(LINES) as Array<keyof typeof LINES>) {
    const others = Object.entries(LINES).filter(([k]) => k !== key).map(([, l]) => l);
    assert.deepEqual(err(site(others)), { kind: 'field', key: `wa.${key}`, rule: 'required' });
    assert.deepEqual(err(site([...others, `${key} = ""`])), { kind: 'field', key: `wa.${key}`, rule: 'min_length' });
    assert.deepEqual(err(site([...others, `${key} = 5`])), { kind: 'field', key: `wa.${key}`, rule: 'type' });
  }
});

test('prod_config: an unknown [wa] key, a credentialed URL, no [wa] and bad TOML are errors', () => {
  assert.deepEqual(err(site([...Object.values(LINES), 'token = "tok-CR209-value"'])), {
    kind: 'field',
    key: 'wa.token',
    rule: 'unknown_key',
  });
  for (const key of ['core_url', 'gowa_url'] as const) {
    const others = Object.entries(LINES).filter(([k]) => k !== key).map(([, l]) => l);
    assert.deepEqual(err(site([...others, `${key} = "http://u:p@host-CR209-value:1"`])), {
      kind: 'field',
      key: `wa.${key}`,
      rule: 'no_credentials',
    });
  }
  assert.deepEqual(err(OTHER), { kind: 'field', key: 'wa', rule: 'required' });
  assert.deepEqual(err(`wa = "CR209-value"\n${OTHER}`), { kind: 'field', key: 'wa', rule: 'type' });
  assert.deepEqual(err(`${site()}core_url = = "CR209-value"\n`), { kind: 'invalid_toml' });
});

test('prod_config: outbound_enabled is true only for the TOML boolean true', () => {
  const cases: Array<[string | null, boolean]> = [
    [null, false],
    ['false', false],
    ['"true"', false],
    ['1', false],
    ['true', true],
  ];
  for (const [value, want] of cases) {
    const lines = [...Object.values(LINES), ...(value === null ? [] : [`outbound_enabled = ${value}`])];
    const r = prodConfig(site(lines));
    assert.ok(r.ok, `${value}: ${JSON.stringify(r)}`);
    assert.equal(r.value.outboundEnabled, want, `outbound_enabled = ${value}`);
  }
});

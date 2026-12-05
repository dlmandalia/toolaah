import assert from 'node:assert/strict';
import { describe, it } from 'node:test';

import { checkTransport } from '../../src/transport_guard/index.ts';

const OK = { ok: true, value: undefined };

describe('transport_guard', () => {
  it('transport_guard refuses production with the fake transport', () => {
    assert.deepEqual(checkTransport({ production: true, transport: 'fake' }), { ok: false, error: 'ProdFakeTransport' });
  });

  it('transport_guard allows production with gowa', () => {
    assert.deepEqual(checkTransport({ production: true, transport: 'gowa', gowa_credentials: { token: 'live-token' } }), OK);
    assert.deepEqual(checkTransport({ production: true, transport: 'gowa' }), OK);
  });

  it('transport_guard allows non-production with the fake transport', () => {
    assert.deepEqual(checkTransport({ production: false, transport: 'fake' }), OK);
  });

  it('transport_guard refuses non-production with GOWA credentials', () => {
    assert.deepEqual(
      checkTransport({ production: false, transport: 'fake', gowa_credentials: { user: '', token: 'live-token' } }),
      { ok: false, error: 'NonProdGowaCredentials' },
    );
    assert.deepEqual(
      checkTransport({ production: false, transport: 'gowa', gowa_credentials: { token: 'live-token' } }),
      { ok: false, error: 'NonProdGowaCredentials' },
    );
  });

  it('transport_guard allows non-production with empty credential values', () => {
    assert.deepEqual(
      checkTransport({ production: false, transport: 'fake', gowa_credentials: { user: '', token: undefined } }),
      OK,
    );
    assert.deepEqual(checkTransport({ production: false, transport: 'fake', gowa_credentials: {} }), OK);
  });

  it('transport_guard refusal text contains none of the supplied credential values', () => {
    const creds = { user: 'u-SENTINEL-1', token: 't-SENTINEL-2' };
    for (const input of [
      { production: false, transport: 'fake' as const, gowa_credentials: creds },
      { production: true, transport: 'fake' as const, gowa_credentials: creds },
    ]) {
      const r = checkTransport(input);
      assert.equal(r.ok, false);
      const text = JSON.stringify(r) + String(r.ok ? '' : r.error);
      for (const v of Object.values(creds)) assert.equal(text.includes(v), false);
    }
  });
});

// Out-of-band core client for setup and for checking what was written.
// Contract: contracts/openapi/core-v1.yaml + paths/trades.yaml.
// X-Source: ui carries no token (FR-1); every write sends Idempotency-Key.
import { randomUUID } from 'node:crypto';
import { CORE_URL, COUNTERPARTY_ID, COMMODITY_ID } from './env.mjs';

export const v1 = (p) => `${CORE_URL}/v1${p}`;

// ETag / If-Match carry `<version>`; tolerate HTTP quoting and a weak prefix.
export const bareVersion = (h) =>
  h == null ? null : String(h).trim().replace(/^W\//, '').replace(/^"(.*)"$/, '$1');

async function call(method, p, { body, ifMatch, idemKey } = {}) {
  const headers = { Accept: 'application/json', 'X-Source': 'ui', 'X-Actor': 'ui' };
  if (body !== undefined) headers['Content-Type'] = 'application/json';
  if (method !== 'GET') headers['Idempotency-Key'] = idemKey ?? randomUUID();
  if (ifMatch !== undefined) headers['If-Match'] = String(ifMatch);
  let res;
  try {
    res = await fetch(v1(p), {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch (e) {
    throw new Error(`core not reachable at ${CORE_URL} (${method} /v1${p}): ${e.cause?.code ?? e.message}`);
  }
  const text = await res.text();
  let json = null;
  try {
    json = text ? JSON.parse(text) : null;
  } catch {
    json = null;
  }
  return { status: res.status, etag: bareVersion(res.headers.get('etag')), json, text };
}

export async function getTrade(id) {
  const r = await call('GET', `/trades/${id}`);
  if (r.status !== 200) throw new Error(`GET /v1/trades/${id} -> ${r.status} ${r.text.slice(0, 200)}`);
  return r;
}

// Wait until the re-allot after the last save is DONE (ETag bumps on DONE),
// so later version checks are not racing the system's own bump.
export async function waitReallotDone(id, hardMs = 3_000) {
  const end = Date.now() + hardMs;
  for (;;) {
    const g = await getTrade(id);
    if (g.json.reallot_state === 'DONE') return g;
    if (Date.now() > end) throw new Error(`trade ${id} reallot_state still ${g.json.reallot_state} after ${hardMs} ms`);
    await new Promise((r) => setTimeout(r, 100));
  }
}

export function patchTrade(id, version, body) {
  return call('PATCH', `/trades/${id}`, { body, ifMatch: version });
}

let seq = 0;
// Fresh FIXED_MCX buy trade from the createTrade contract fixture. Premium
// varies per call so the NFR-25 duplicate key never matches an earlier run.
export async function createTrade({ qtyE4 = '300000', premiumPaise } = {}) {
  seq += 1;
  const premium =
    premiumPaise ?? String(50000 + ((Date.now() / 1000) % 5000 | 0) * 100 + seq * 100);
  const body = {
    side: 'buy',
    pricing_type: 'FIXED_MCX',
    trade_type: 'standard',
    counterparty_id: COUNTERPARTY_ID,
    commodity_id: COMMODITY_ID,
    qty: { value: qtyE4, unit_code: 'kg' },
    premium_paise: premium,
    mcx_paise: '15016900',
    promised_date: '2026-12-01',
  };
  const r = await call('POST', '/trades', { body });
  if (r.status !== 201) throw new Error(`POST /v1/trades -> ${r.status} ${r.text.slice(0, 200)}`);
  if (!r.json || r.json.id == null || r.json.version == null || !r.json.ref) {
    throw new Error(`POST /v1/trades body lacks id/version/ref: ${r.text.slice(0, 200)}`);
  }
  return r.json;
}

// qty is a string i64 at 1e-4 of the base unit (core-v1.yaml wire format).
export const kgToE4 = (kg) => String(Math.round(kg * 10_000));
export const e4ToKg = (e4) => Number(e4) / 10_000;
// money is a string i64 in paise.
export const rupeesToPaise = (r) => String(Math.round(r * 100));
export const paiseToRupees = (p) => Number(p) / 100;

// Run inputs for the U3.03 flows. All are read from the test runner's
// environment (the compose services themselves take no env, ADR-014; this is
// only the Playwright process).
//
//   TOOLAAH_UI_URL        UI entry URL. Unset = the in-repo prototype file,
//                         which is the red stub: it has no backend, so every
//                         flow must fail against it.
//   TOOLAAH_CORE_URL      core base, without /v1 (compose.test.yml: 127.0.0.1:18080).
//   TOOLAAH_E2E_COUNTERPARTY_ID, TOOLAAH_E2E_COMMODITY_ID
//                         ids used to create throwaway trades (default: the
//                         createTrade contract fixture, 7 and 1).
//   TOOLAAH_E2E_LEDGER    nav entry that lists the seeded trades (default
//                         'Silver Ledger').
//   TOOLAAH_E2E_REALLOT_TRADE_ID
//                         id of a trade that is already allocated to bars and
//                         has a delivery shown on the Delivery Dashboard; the
//                         full-stack run seeds it. Required by reallot.spec.
//   TOOLAAH_E2E_REALLOT_QTY_STEP_KG
//                         kg added to that trade's qty to force a re-allot
//                         with a visible impact (default 30, one silver peti).
import { fileURLToPath, pathToFileURL } from 'node:url';
import path from 'node:path';

const here = path.dirname(fileURLToPath(import.meta.url));
export const REPO_ROOT = path.resolve(here, '..', '..', '..', '..');
export const PROTOTYPE_URL = pathToFileURL(
  path.join(REPO_ROOT, 'design', 'prototype', 'screens', 'index.html'),
).href;

const env = (k, d) => {
  const v = process.env[k];
  return v === undefined || v === '' ? d : v;
};

export const UI_URL = env('TOOLAAH_UI_URL', PROTOTYPE_URL);
export const CORE_URL = env('TOOLAAH_CORE_URL', 'http://127.0.0.1:18080').replace(/\/+$/, '');
export const COUNTERPARTY_ID = Number(env('TOOLAAH_E2E_COUNTERPARTY_ID', '7'));
export const COMMODITY_ID = Number(env('TOOLAAH_E2E_COMMODITY_ID', '1'));
export const LEDGER = env('TOOLAAH_E2E_LEDGER', 'Silver Ledger');
export const REALLOT_TRADE_ID = env('TOOLAAH_E2E_REALLOT_TRADE_ID', '');
export const REALLOT_QTY_STEP_KG = Number(env('TOOLAAH_E2E_REALLOT_QTY_STEP_KG', '30'));

// Numbers from the contract (core-v1.yaml "Server deadlines", trades.yaml,
// 04-lld/03-w3.md §3). Single-sample asserts use the hard limits; p95 needs
// n >= 200 and belongs to U3.02c.
export const SAVE_HARD_MS = 1_500;
export const REALLOT_CAP_MS = 1_500;
export const REALLOT_HARD_MS = 3_000;
export const POLL_INTERVAL_MS = 250;
// Allowance for browser request-event timestamp jitter when measuring the
// gap between two poll requests. It is not a relaxation of the 250 ms rule:
// a client polling at 250 ms shows a median gap of 250 ms plus scheduling.
export const POLL_JITTER_MS = 50;

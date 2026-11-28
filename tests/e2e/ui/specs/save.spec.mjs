// U3.03 flow 1: UI save (AT-NFR-2-a, FR-1, NFR-17).
// Save latency for the NFR-2 p95/p99 gate is read from the M35 clock points
// (04-lld/03-w3.md §5), not from Playwright; here a single save only has to
// meet the contract's hard server deadline (core-v1.yaml: UI save hard 1.5 s).
import { test, expect } from '@playwright/test';
import { createTrade, getTrade, bareVersion, rupeesToPaise, kgToE4, e4ToKg, paiseToRupees } from '../lib/api.mjs';
import { SAVE_HARD_MS } from '../lib/env.mjs';
import {
  openUi,
  openBookingEditor,
  premiumField,
  qtyField,
  saveButton,
  isTradePatch,
} from '../lib/ui.mjs';

// TradePatch has additionalProperties: false (core-v1.yaml).
const TRADE_PATCH_KEYS = new Set([
  'side', 'pricing_type', 'trade_type', 'counterparty_id', 'commodity_id', 'qty',
  'premium_paise', 'mcx_paise', 'gst_incl_price_paise', 'duty_inr_per_unit_paise',
  'spot_usd_oz_e4', 'spot_prem_usd_oz_e4', 'fx_usd_inr_e4', 'promised_date',
]);

async function saveAndCatch(page, dialog, id) {
  const [resp] = await Promise.all([
    page.waitForResponse((r) => isTradePatch(id)(r.request())),
    saveButton(dialog).click(),
  ]);
  return resp;
}

test.describe('U3.03 save', () => {
  test('U3_03_FR_1_ui_opens_without_login', async ({ page }) => {
    await openUi(page);
    await expect(page.locator('input[type="password"]:visible')).toHaveCount(0);
    await expect(page.locator('input[autocomplete="current-password"]')).toHaveCount(0);
  });

  test('AT-NFR-2-a save: edited premium is committed, shown again and persisted', async ({ page }) => {
    const t = await createTrade();
    const newRupees = paiseToRupees(t.premium_paise) + 25;

    await openUi(page);
    const dialog = await openBookingEditor(page, t.ref);
    await premiumField(dialog).fill(String(newRupees));
    const resp = await saveAndCatch(page, dialog, t.id);
    await resp.finished();

    expect(resp.status()).toBe(200);
    const body = await resp.json();
    expect(body.id).toBe(t.id);
    expect(body.premium_paise).toBe(rupeesToPaise(newRupees));
    expect(body.version).toBeGreaterThan(t.version);
    expect(bareVersion(resp.headers()['etag'])).toBe(String(body.version));

    const timing = resp.request().timing();
    const saveMs = timing.responseEnd - Math.max(0, timing.requestStart);
    test.info().annotations.push({ type: 'save_ms_browser', description: String(Math.round(saveMs)) });
    expect(saveMs).toBeLessThanOrEqual(SAVE_HARD_MS);

    await expect(page.getByRole('dialog')).toBeHidden();
    const again = await openBookingEditor(page, t.ref);
    await expect.poll(async () => Number(await premiumField(again).inputValue())).toBe(newRupees);

    const g = await getTrade(t.id);
    expect(g.json.premium_paise).toBe(rupeesToPaise(newRupees));
  });

  test('AT-NFR-2-a save request: If-Match is the loaded version, Idempotency-Key set, X-Source ui, no token', async ({ page }) => {
    const t = await createTrade();
    await openUi(page);
    const dialog = await openBookingEditor(page, t.ref);
    await premiumField(dialog).fill(String(paiseToRupees(t.premium_paise) + 10));
    const resp = await saveAndCatch(page, dialog, t.id);
    const req = resp.request();
    const h = await req.allHeaders();

    expect(bareVersion(h['if-match'])).toBe(String(t.version));
    expect((h['idempotency-key'] ?? '').trim().length).toBeGreaterThan(0);
    expect(h['x-source']).toBe('ui');
    expect(h['authorization']).toBeUndefined();

    const sent = req.postDataJSON();
    for (const k of Object.keys(sent)) expect(TRADE_PATCH_KEYS.has(k), `unexpected TradePatch key ${k}`).toBe(true);
    expect(typeof sent.premium_paise).toBe('string');
    expect(resp.status()).toBe(200);
  });

  test('AT-NFR-2-a save units: kg and rupees go on the wire as e4 and paise strings, no float drift', async ({ page }) => {
    const t = await createTrade({ qtyE4: '300000' });
    const kg = 31.125; // 3 dp, inside the SCR-07 step of 0.001
    const rupees = paiseToRupees(t.premium_paise) + 1;

    await openUi(page);
    const dialog = await openBookingEditor(page, t.ref);
    await qtyField(dialog).fill(String(kg));
    await premiumField(dialog).fill(String(rupees));
    const resp = await saveAndCatch(page, dialog, t.id);
    expect(resp.status()).toBe(200);

    const sent = resp.request().postDataJSON();
    expect(sent.qty).toEqual({ value: '311250', unit_code: 'kg' });
    expect(sent.premium_paise).toBe(rupeesToPaise(rupees));

    const g = await getTrade(t.id);
    expect(g.json.qty).toEqual({ value: kgToE4(kg), unit_code: 'kg' });
    expect(g.json.premium_paise).toBe(rupeesToPaise(rupees));

    await expect(page.getByRole('dialog')).toBeHidden();
    const again = await openBookingEditor(page, t.ref);
    await expect.poll(async () => Number(await qtyField(again).inputValue())).toBe(e4ToKg(g.json.qty.value));
  });

  test('AT-NFR-2-a save double-click commits exactly one write (NFR-17)', async ({ page }) => {
    const t = await createTrade();
    const rupees = paiseToRupees(t.premium_paise) + 7;
    const responses = [];
    page.on('response', (r) => {
      if (isTradePatch(t.id)(r.request())) responses.push(r);
    });

    await openUi(page);
    const dialog = await openBookingEditor(page, t.ref);
    await premiumField(dialog).fill(String(rupees));
    await Promise.all([
      page.waitForResponse((r) => isTradePatch(t.id)(r.request())),
      saveButton(dialog).dblclick(),
    ]);
    await page.waitForTimeout(1_000);

    const committed = responses.filter(
      (r) => r.status() === 200 && r.headers()['idempotent-replay'] !== 'true',
    );
    expect(committed).toHaveLength(1);
    // Every PATCH the double-click sent must have been answered without a
    // server error; a replay is 200 + Idempotent-Replay, a second distinct
    // write is the failure counted above.
    for (const r of responses) expect(r.status()).toBeLessThan(500);

    const g = await getTrade(t.id);
    expect(g.json.premium_paise).toBe(rupeesToPaise(rupees));
  });
});

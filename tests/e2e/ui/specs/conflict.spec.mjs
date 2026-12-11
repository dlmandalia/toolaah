// U3.03 flow 2: stale-version save (AT-FR-10-a).
// FR-10: a UI save with a stale expected_version returns 409, no write.
// Contract: PATCH /trades/{id} 409 / 2001 VERSION_STALE, problem+json, 0 writes.
import { test, expect } from '@playwright/test';
import {
  createTrade,
  getTrade,
  patchTrade,
  waitReallotDone,
  bareVersion,
  rupeesToPaise,
  paiseToRupees,
} from '../lib/api.mjs';
import {
  openUi,
  openBookingEditor,
  premiumField,
  saveButton,
  feedback,
  isTradePatch,
  goNav,
} from '../lib/ui.mjs';
import { NAMES } from '../lib/names.mjs';

const CONFLICT_TEXT = /conflict|changed|stale|newer|out of date|reload|refresh/i;

// UI has loaded the trade at v0; another actor then saves premium X (v1).
async function staleSetup(page) {
  const t = await createTrade();
  await openUi(page);
  const dialog = await openBookingEditor(page, t.ref);
  const otherRupees = paiseToRupees(t.premium_paise) + 40;
  const other = await patchTrade(t.id, t.version, { premium_paise: rupeesToPaise(otherRupees) });
  expect(other.status, `out-of-band PATCH: ${other.text.slice(0, 200)}`).toBe(200);
  const settled = await waitReallotDone(t.id);
  expect(Number(settled.etag)).toBeGreaterThan(t.version);
  return { t, dialog, otherRupees, v1: Number(settled.etag) };
}

test.describe('U3.03 409 conflict', () => {
  test('AT-FR-10-a stale save gets 409 VERSION_STALE, user sees the conflict, nothing written', async ({ page }) => {
    const { t, dialog, otherRupees, v1 } = await staleSetup(page);
    const mine = otherRupees + 15;
    await premiumField(dialog).fill(String(mine));
    const [resp] = await Promise.all([
      page.waitForResponse((r) => isTradePatch(t.id)(r.request())),
      saveButton(dialog).click(),
    ]);

    expect(bareVersion((await resp.request().allHeaders())['if-match'])).toBe(String(t.version));
    expect(resp.status()).toBe(409);
    expect(resp.headers()['content-type'] ?? '').toContain('application/problem+json');
    const problem = await resp.json();
    expect(problem.code).toBe('VERSION_STALE');
    expect(problem.code_num).toBe(2001);
    expect(problem.status).toBe(409);

    await expect(feedback(page).filter({ hasText: CONFLICT_TEXT })).toBeVisible();

    const g = await getTrade(t.id);
    expect(g.json.premium_paise).toBe(rupeesToPaise(otherRupees));
    expect(g.json.premium_paise).not.toBe(rupeesToPaise(mine));
    expect(g.json.version).toBe(v1);
    expect(Number(g.etag)).toBe(v1);
  });

  test('AT-FR-10-a after 409 the UI does not retry with the newer version on its own', async ({ page }) => {
    const { t, dialog, otherRupees } = await staleSetup(page);
    const patches = [];
    page.on('request', (r) => {
      if (isTradePatch(t.id)(r)) patches.push(r);
    });
    await premiumField(dialog).fill(String(otherRupees + 3));
    const [resp] = await Promise.all([
      page.waitForResponse((r) => isTradePatch(t.id)(r.request())),
      saveButton(dialog).click(),
    ]);
    expect(resp.status()).toBe(409);
    await page.waitForTimeout(1_500);

    expect(patches).toHaveLength(1);
    const g = await getTrade(t.id);
    expect(g.json.premium_paise).toBe(rupeesToPaise(otherRupees));
  });

  test('AT-FR-10-a after 409, reopening shows the other save and a new save uses the new version', async ({ page }) => {
    const { t, dialog, otherRupees, v1 } = await staleSetup(page);
    await premiumField(dialog).fill(String(otherRupees + 9));
    const [stale] = await Promise.all([
      page.waitForResponse((r) => isTradePatch(t.id)(r.request())),
      saveButton(dialog).click(),
    ]);
    expect(stale.status()).toBe(409);

    if (await page.getByRole('dialog').isVisible()) await page.keyboard.press('Escape');
    await expect(page.getByRole('dialog')).toBeHidden();
    await goNav(page, NAMES.deliveryDashboard);
    const fresh = await openBookingEditor(page, t.ref);
    await expect.poll(async () => Number(await premiumField(fresh).inputValue())).toBe(otherRupees);

    const final = otherRupees + 2;
    await premiumField(fresh).fill(String(final));
    const [ok] = await Promise.all([
      page.waitForResponse((r) => isTradePatch(t.id)(r.request())),
      saveButton(fresh).click(),
    ]);
    expect(bareVersion((await ok.request().allHeaders())['if-match'])).toBe(String(v1));
    expect(ok.status()).toBe(200);
    expect((await getTrade(t.id)).json.premium_paise).toBe(rupeesToPaise(final));
  });
});

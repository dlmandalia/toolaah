// Browser helpers built only on the names in names.mjs.
import { expect } from '@playwright/test';
import { NAMES } from './names.mjs';
import { UI_URL, LEDGER } from './env.mjs';

const pathOf = (u) => {
  try {
    return new URL(u).pathname;
  } catch {
    return '';
  }
};

// Request matchers on the core paths (any origin; the UI may proxy /v1).
export const isTradePatch = (id) => (r) =>
  r.method() === 'PATCH' && pathOf(r.url()).endsWith(`/v1/trades/${id}`);
export const isTradeGet = (id) => (r) =>
  r.method() === 'GET' && pathOf(r.url()).endsWith(`/v1/trades/${id}`);
export const isTradeEvents = (id) => (r) =>
  r.method() === 'GET' && pathOf(r.url()).endsWith(`/v1/trades/${id}/events`);
export const EVENTS_GLOB = '**/v1/trades/*/events*';

// FR-1: no login. The UI must open straight onto the workspace, so this does
// not click through any login form.
export async function openUi(page) {
  await page.goto(UI_URL);
  await expect(page.getByRole(NAMES.nav.role, { name: NAMES.nav.name })).toBeVisible();
}

export async function goNav(page, name) {
  await page
    .getByRole(NAMES.nav.role, { name: NAMES.nav.name })
    .getByRole('button', { name, exact: true })
    .click();
}

export const bookingPanel = (page, ref) => page.getByRole('article').filter({ hasText: ref });

// Ledger -> booking panel for `ref` -> Edit booking -> the booking dialog.
export async function openBookingEditor(page, ref, ledger = LEDGER) {
  await goNav(page, ledger);
  const panel = bookingPanel(page, ref);
  await expect(panel).toHaveCount(1);
  await panel.getByRole('button', { name: NAMES.editBooking, exact: true }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toBeVisible();
  return dialog;
}

export const qtyField = (dialog) => dialog.getByLabel(NAMES.qtyKg, { exact: true });
export const premiumField = (dialog) => dialog.getByLabel(NAMES.premium, { exact: true });
export const saveButton = (dialog) =>
  dialog.getByRole('button', { name: NAMES.saveBooking, exact: true });

export const feedback = (page) =>
  page.getByRole(NAMES.feedbackRoles[0]).or(page.getByRole(NAMES.feedbackRoles[1]));

export const allocatedActual = (panel) => panel.getByText(NAMES.allocatedActual);

// Survives client-side navigation and re-render; lost on any document reload.
export async function markDocument(page) {
  await page.evaluate(() => {
    window.__u303_doc = 'same-document';
  });
}
export const documentMark = (page) => page.evaluate(() => window.__u303_doc ?? null);

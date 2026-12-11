// Proves every element name in lib/names.mjs exists in the in-repo prototype
// (design/prototype/screens/index.html). Not a product test: it never talks
// to core, and it clicks the prototype's demo login, which the product must
// not have (FR-1, checked in specs/save.spec.mjs).
import { test, expect } from '@playwright/test';
import { NAMES, PROTOTYPE_REF } from '../lib/names.mjs';
import { PROTOTYPE_URL } from '../lib/env.mjs';
import {
  goNav,
  bookingPanel,
  allocatedActual,
  openBookingEditor,
  qtyField,
  premiumField,
  saveButton,
  feedback,
} from '../lib/ui.mjs';

test('U3_03_names_resolve_in_prototype', async ({ page }) => {
  await page.goto(PROTOTYPE_URL);
  await page.getByRole('button', { name: NAMES.loginSubmit, exact: true }).click();
  await expect(page.getByRole(NAMES.nav.role, { name: NAMES.nav.name })).toBeVisible();

  const dialog = await openBookingEditor(page, PROTOTYPE_REF, 'Silver Ledger');
  await expect(qtyField(dialog)).toBeEditable();
  await expect(premiumField(dialog)).toBeEditable();
  await expect(saveButton(dialog)).toBeEnabled();
  await saveButton(dialog).click();
  await expect(page.getByRole('dialog')).toBeHidden();
  await expect(feedback(page)).toBeVisible();

  await goNav(page, NAMES.deliveryDashboard);
  await expect(allocatedActual(bookingPanel(page, PROTOTYPE_REF))).toBeVisible();
});

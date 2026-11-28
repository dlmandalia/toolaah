// U3.03 flow 3: edit after allocation -> re-allot -> impact shown in the
// browser without a reload (AT-FR-22-a, NFR-2), over SSE and over the
// 250 ms poll fallback.
// Contract: PATCH 200 after COMMIT with reallot_state PENDING; re-allot runs
// after COMMIT; SSE GET /trades/{id}/events `reallot` {trade_id, reallot_state,
// version}; GET /trades/{id} poll at <= 250 ms when SSE is down; ETag bumps
// on DONE. Visible: cap 1.5 s, hard 3 s (04-lld/03-w3.md §3).
//
// Two pages share one browser context: the watcher sits on the Delivery
// Dashboard showing the trade's delivery, the editor saves the change from
// the ledger. The watcher must update by itself.
import { test, expect } from '@playwright/test';
import { getTrade, patchTrade, waitReallotDone, bareVersion, kgToE4, e4ToKg } from '../lib/api.mjs';
import {
  REALLOT_TRADE_ID,
  REALLOT_QTY_STEP_KG,
  REALLOT_CAP_MS,
  REALLOT_HARD_MS,
  POLL_INTERVAL_MS,
  POLL_JITTER_MS,
} from '../lib/env.mjs';
import {
  openUi,
  goNav,
  bookingPanel,
  allocatedActual,
  openBookingEditor,
  qtyField,
  saveButton,
  isTradePatch,
  isTradeGet,
  isTradeEvents,
  EVENTS_GLOB,
  markDocument,
  documentMark,
} from '../lib/ui.mjs';
import { NAMES } from '../lib/names.mjs';

let base; // trade as found before each test

test.beforeEach(async () => {
  if (!REALLOT_TRADE_ID) {
    throw new Error('TOOLAAH_E2E_REALLOT_TRADE_ID is not set: the full-stack run must seed an allocated trade');
  }
  base = await waitReallotDone(REALLOT_TRADE_ID);
});

// Put qty back so every run starts from the seeded allocation.
test.afterEach(async () => {
  if (!base) return;
  const now = await waitReallotDone(REALLOT_TRADE_ID).catch(() => null);
  if (now && now.json.qty.value !== base.json.qty.value) {
    await patchTrade(REALLOT_TRADE_ID, now.etag, { qty: base.json.qty });
    await waitReallotDone(REALLOT_TRADE_ID).catch(() => null);
  }
});

async function openWatcher(page, ref) {
  await openUi(page);
  await goNav(page, NAMES.deliveryDashboard);
  const panel = bookingPanel(page, ref);
  await expect(panel).toHaveCount(1);
  const cell = allocatedActual(panel);
  await expect(cell).toBeVisible();
  await markDocument(page);
  return cell;
}

// Editor page: bump qty by one step and save; returns the PATCH response and
// the wall time it arrived.
async function editQty(editor, trade, deltaKg) {
  const dialog = await openBookingEditor(editor, trade.ref);
  const kg = e4ToKg(trade.qty.value) + deltaKg;
  await qtyField(dialog).fill(String(kg));
  const [resp] = await Promise.all([
    editor.waitForResponse((r) => isTradePatch(trade.id)(r.request())),
    saveButton(dialog).click(),
  ]);
  return { resp, at: Date.now(), kg };
}

async function waitChanged(cell, before, sinceMs) {
  await expect(cell).not.toHaveText(before, { timeout: REALLOT_HARD_MS, useInnerText: true });
  return Date.now() - sinceMs;
}

test.describe('U3.03 re-allot shown', () => {
  test('AT-FR-22-a edit after allocation re-allots and the impact appears over SSE without reload', async ({ context }) => {
    const t = base.json;
    const watcher = await context.newPage();
    const sse = watcher.waitForRequest(isTradeEvents(t.id), { timeout: 10_000 });
    const cell = await openWatcher(watcher, t.ref);
    const sseReq = await sse;
    expect((await sseReq.allHeaders())['accept'] ?? '').toContain('text/event-stream');
    const before = (await cell.innerText()).trim();

    const editor = await context.newPage();
    await openUi(editor);
    const { resp, at, kg } = await editQty(editor, t, REALLOT_QTY_STEP_KG);
    expect(resp.status()).toBe(200);
    const saved = await resp.json();
    expect(saved.qty).toEqual({ value: kgToE4(kg), unit_code: 'kg' });
    expect(saved.reallot_state).toBe('PENDING');
    expect(saved.version).toBeGreaterThan(t.version);

    const visibleMs = await waitChanged(cell, before, at);
    test.info().annotations.push({ type: 'reallot_visible_ms_sse', description: String(visibleMs) });
    test.info().annotations.push({ type: 'reallot_cap_ms', description: String(REALLOT_CAP_MS) });
    expect(visibleMs).toBeLessThanOrEqual(REALLOT_HARD_MS);
    expect(await documentMark(watcher)).toBe('same-document');

    const done = await getTrade(t.id);
    expect(done.json.reallot_state).toBe('DONE');
    expect(Number(done.etag)).toBeGreaterThan(saved.version);
  });

  test('AT-FR-22-a with SSE dropped the watcher polls GET /trades/{id} at 250 ms and still shows the impact', async ({ context }) => {
    const t = base.json;
    const blocked = [];
    await context.route(EVENTS_GLOB, (route) => {
      blocked.push(Date.now());
      return route.abort('connectionreset');
    });
    const watcher = await context.newPage();
    const polls = [];
    watcher.on('request', (r) => {
      if (isTradeGet(t.id)(r)) polls.push(Date.now());
    });
    const cell = await openWatcher(watcher, t.ref);
    const before = (await cell.innerText()).trim();

    // Fallback must already be running while the stream is down.
    await expect.poll(() => polls.length, { timeout: REALLOT_HARD_MS }).toBeGreaterThanOrEqual(4);
    expect(blocked.length).toBeGreaterThan(0);

    const editor = await context.newPage();
    await openUi(editor);
    const { resp, at } = await editQty(editor, t, REALLOT_QTY_STEP_KG);
    expect(resp.status()).toBe(200);
    const pollsBeforeSave = polls.filter((p) => p <= at).length;

    const visibleMs = await waitChanged(cell, before, at);
    test.info().annotations.push({ type: 'reallot_visible_ms_poll', description: String(visibleMs) });
    expect(visibleMs).toBeLessThanOrEqual(REALLOT_HARD_MS);
    expect(await documentMark(watcher)).toBe('same-document');
    expect(polls.length).toBeGreaterThan(pollsBeforeSave);

    const gaps = polls.slice(1).map((p, i) => p - polls[i]).sort((a, b) => a - b);
    const median = gaps[Math.floor(gaps.length / 2)];
    test.info().annotations.push({ type: 'poll_gap_median_ms', description: String(median) });
    expect(median).toBeLessThanOrEqual(POLL_INTERVAL_MS + POLL_JITTER_MS);
  });

  test('AT-FR-22-a after re-allot DONE the next UI save sends the bumped ETag and is accepted', async ({ context }) => {
    const t = base.json;
    const watcher = await context.newPage();
    const cell = await openWatcher(watcher, t.ref);
    const before = (await cell.innerText()).trim();

    const editor = await context.newPage();
    await openUi(editor);
    const first = await editQty(editor, t, REALLOT_QTY_STEP_KG);
    expect(first.resp.status()).toBe(200);
    await waitChanged(cell, before, first.at);
    const middle = (await cell.innerText()).trim();
    const done = await waitReallotDone(t.id);

    // Same page, no reload: put the qty back through the UI.
    const back = await openBookingEditor(editor, t.ref);
    await qtyField(back).fill(String(e4ToKg(t.qty.value)));
    const [resp] = await Promise.all([
      editor.waitForResponse((r) => isTradePatch(t.id)(r.request())),
      saveButton(back).click(),
    ]);
    expect(bareVersion((await resp.request().allHeaders())['if-match'])).toBe(done.etag);
    expect(resp.status()).toBe(200);
    // One peti less must move the allocation again, again without reload.
    await expect(cell).not.toHaveText(middle, { timeout: REALLOT_HARD_MS, useInnerText: true });
    expect(await documentMark(watcher)).toBe('same-document');
  });
});

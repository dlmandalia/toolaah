// CR-222 AC8, AC9: the built app (vite preview) with the gate fixture and clock, driven by real mouse and keyboard.
// Clicks all 11 nav buttons, runs the reserve, decision, issue and receipt chain, the empty-reference receipt toast
// and the demo API key create/close, and lists every request the page makes. Run from the repo root:
//   node evidence/CR-222/app-check.cjs [appUrl]
const path = require('path');
const { chromium } = require(path.resolve('tools/ui-fidelity/node_modules/playwright'));
const fixture = require(path.resolve('tools/ui-fidelity/fixtures/v1.json'));
const app = process.argv[2] || 'http://localhost:5173/';
let failed = 0;
const check = (what, ok, detail = '') => { if (!ok) failed++; console.log(`${ok ? 'OK  ' : 'FAIL'} ${what}${detail ? ` | ${detail}` : ''}`); };

(async () => {
  const b = await chromium.launch();
  const ctx = await b.newContext({ timezoneId: 'Asia/Kolkata', locale: 'en-US' });
  const calls = [];
  const others = [];
  const origin = new URL(app).origin;
  async function open() {
    const page = await ctx.newPage();
    await page.clock.setFixedTime(new Date('2026-11-07T10:00:00+05:30'));
    page.on('request', (r) => { if (!r.url().startsWith(`${origin}/v1/`)) others.push(`${r.method()} ${r.url()}`); });
    await page.route((u) => u.pathname.startsWith('/v1/'), (r) => {
      const u = new URL(r.request().url());
      calls.push(`${r.request().method()} ${u.pathname}${u.search}`);
      r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(fixture[u.pathname]) });
    });
    await page.goto(app, { waitUntil: 'networkidle' });
    return page;
  }
  const nav = (page, label) => page.locator(`#nav button:text-is("${label}")`).click();
  const content = (page, name) => page.locator(`#content button:text-is("${name}")`);
  const dialogButton = (page, name) => page.locator(`dialog button:text-is("${name}")`);
  const toast = (page) => page.locator('#toast').textContent();

  // Every destination mounts a screen.
  let page = await open();
  const labels = await page.locator('#nav button').allTextContents();
  check('11 nav buttons', labels.length === 11, labels.join(', '));
  const missing = [];
  for (const label of labels) {
    await nav(page, label);
    await page.waitForFunction(() => !document.querySelector('#content [role=status]'));
    if ((await page.locator('#content').textContent()).includes('Not built yet')) missing.push(label);
  }
  check('no destination shows "Not built yet"', missing.length === 0, missing.join(', ') || 'all 11 render a screen');
  check('no input[type=password]', (await page.locator('input[type=password]').count()) === 0);
  await page.close();

  // Reserve on Stock, record the shortfall decision, issue documents, confirm receipt.
  page = await open();
  await nav(page, 'Stock');
  await content(page, 'Reserve for DL-2041').click();
  check('Reserve for DL-2041 toasts', (await toast(page)) === 'Demo bar reserved exclusively to DL-2041.');
  check('the Stock button becomes Release reservation', await content(page, 'Release reservation').isEnabled());
  await nav(page, 'Delivery Dashboard');
  check('Allocated actual shows the delivery actual weight', (await page.locator('#content .grid strong').nth(1).textContent()) === '31.000kg');
  await content(page, 'Record shortfall release decision').click();
  await page.locator('#decisionReason').fill('Dealer approved');
  await dialogButton(page, 'Record explicit decision').click();
  check('Record explicit decision: the notice says dealer decision recorded', (await page.locator('#content .notice').textContent()).endsWith('Known shortfall: dealer decision recorded.'));
  await content(page, 'Documents').click();
  check('Issue demo DO & pro forma is enabled after reserve and decision', await dialogButton(page, 'Issue demo DO & pro forma').isEnabled());
  await dialogButton(page, 'Issue demo DO & pro forma').click();
  check('Issue toasts and closes', (await toast(page)) === 'Demo DO and pro forma issued. Allocation is now frozen.' && !(await page.locator('dialog#modal').evaluate((d) => d.open)));
  check('the button reads Documents · issued', (await content(page, 'Documents · issued').count()) === 1);
  await nav(page, 'Stock');
  check("Stock's button is disabled after issue", await content(page, 'Release reservation').isDisabled());
  await nav(page, 'Delivery Dashboard');
  await content(page, 'Confirm receipt').click();
  check('Confirm selected received bars is enabled after issue', await dialogButton(page, 'Confirm selected received bars').isEnabled());
  await dialogButton(page, 'Confirm selected received bars').click();
  const missingRef = await toast(page);
  check('an empty reference toasts', missingRef === 'Choose a received bar and provide a matched confirmation reference.', missingRef);
  await page.locator('#receiptRef').fill('CONF-1');
  await dialogButton(page, 'Confirm selected received bars').click();
  check('a reference confirms receipt', (await toast(page)) === 'Demo nominal receipt confirmed once; weight treatment remains Not chosen.');
  check('the badge reads Receipt confirmed', (await page.locator('#content .row .badge').textContent()) === 'Receipt confirmed');
  await nav(page, 'Activity history');
  const steps = await page.locator('#content .steps li').allTextContents();
  check('Activity history shows the chain', steps[1].includes('bar 000471 reserved') && steps[4].includes('confirmed once'), steps.slice(1).join(' / '));

  // Settings: Create demo API key, then Close.
  await nav(page, 'Settings');
  await content(page, 'Create demo API key').click();
  check('Create demo API key: the dialog shows the fixed text', (await page.locator('dialog code').textContent()) === 'DEMO-ONLY-KEY-NOT-VALID');
  await dialogButton(page, 'Close').click();
  check('after Close, Create demo API key is disabled', await content(page, 'Create demo API key').isDisabled());
  check('after Close, Revoke demo API key is enabled', await content(page, 'Revoke demo API key').isEnabled());
  check('no input[type=password]', (await page.locator('input[type=password]').count()) === 0);
  const stored = await page.evaluate(() => [localStorage.length, sessionStorage.length, document.cookie]);
  check('nothing stored', stored[0] === 0 && stored[1] === 0 && stored[2] === '', JSON.stringify(stored));
  await page.close();

  console.log(`requests: ${[...new Set(calls)].join(', ')}`);
  check('every /v1 request is a GET', calls.length > 0 && calls.every((c) => c.startsWith('GET /v1/')));
  console.log(`other requests: ${[...new Set(others)].join(', ')}`);
  check('every other request is a same-origin GET for the app files', others.every((c) => c.startsWith(`GET ${origin}/`)));
  await b.close();
  console.log(failed ? `FAILED: ${failed}` : 'ALL OK');
  process.exit(failed ? 1 : 0);
})();

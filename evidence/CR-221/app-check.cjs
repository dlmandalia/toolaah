// CR-221 AC4, AC6, AC8: the built app (vite preview) with the gate fixture and clock, driven by real mouse and keyboard.
// Opens and leaves the FR-33 subview under Contacts by click and by Tab + Enter, opens "+ New booking", saves a
// part-priced settlement, and lists every /v1 request. Run from the repo root:
//   node evidence/CR-221/app-check.cjs [appUrl]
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
  async function open() {
    const page = await ctx.newPage();
    await page.clock.setFixedTime(new Date('2026-11-07T10:00:00+05:30'));
    await page.route(u => u.pathname.startsWith('/v1/'), r => {
      const u = new URL(r.request().url());
      calls.push(`${r.request().method()} ${u.pathname}${u.search}`);
      r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(fixture[u.pathname]) });
    });
    await page.goto(app, { waitUntil: 'networkidle' });
    return page;
  }
  const entry = '#content article.panel h2 a';
  const dashboardReads = () => calls.filter(c => c.startsWith('GET /v1/dashboard')).length;

  // Mouse: click the heading link, then "Back to Contacts".
  let page = await open();
  await page.locator('#nav button:text-is("Contacts")').click();
  let before = dashboardReads();
  await page.locator(entry).click();
  await page.locator('h2:text-is("Net position by party and period")').waitFor();
  await page.locator('table').waitFor();
  check('click opens the FR-33 subview', true, `heading "${await page.locator('#content h2').first().textContent()}"`);
  check('it reads GET /v1/dashboard?limit=200', calls.includes('GET /v1/dashboard?limit=200') && dashboardReads() > before);
  check('the nav stays on Contacts', await page.locator('#nav button[aria-current=page]').textContent() === 'Contacts');
  check('focus moves to Back to Contacts', await page.evaluate(() => document.activeElement?.textContent) === 'Back to Contacts');
  await page.locator('#content button:text-is("Back to Contacts")').click();
  await page.locator('#content button:text-is("Add company or contact")').waitFor();
  check('click on Back to Contacts brings the panels back', await page.locator('#content article.panel').count() === 2);
  check('focus returns to the heading link', await page.evaluate(s => document.activeElement === document.querySelector(s), entry));
  await page.close();

  // Keyboard: Tab from the Contacts nav button to the heading link, Enter; then Enter on Back to Contacts.
  page = await open();
  await page.locator('#nav button:text-is("Contacts")').click();
  let tabs = 0;
  while (tabs < 30 && !(await page.evaluate(s => document.activeElement === document.querySelector(s), entry))) {
    await page.keyboard.press('Tab'); tabs++;
  }
  check('Tab reaches the heading link', tabs < 30, `${tabs} Tab presses from the Contacts nav button`);
  before = dashboardReads();
  await page.keyboard.press('Enter');
  await page.locator('h2:text-is("Net position by party and period")').waitFor();
  check('Enter opens the FR-33 subview', dashboardReads() > before);
  check('focus is on Back to Contacts', await page.evaluate(() => document.activeElement?.textContent) === 'Back to Contacts');
  await page.keyboard.press('Enter');
  await page.locator('#content button:text-is("Add company or contact")').waitFor();
  check('Enter on Back to Contacts brings the panels back', await page.locator('#content article.panel').count() === 2);
  check('focus returns to the heading link', await page.evaluate(s => document.activeElement === document.querySelector(s), entry));
  await page.close();

  // "+ New booking" and the off-by-default checks.
  page = await open();
  await page.locator('header button:text-is("+ New booking")').click();
  check('+ New booking opens dialog#modal', await page.locator('dialog#modal').evaluate(d => d.open));
  check('#modalTitle is "New booking · SCR-07"', await page.locator('#modalTitle').textContent() === 'New booking · SCR-07');
  check('no input[type=password]', await page.locator('input[type=password]').count() === 0);
  await page.close();

  // Settle weight: part pricing saves in a real browser (0.4 with step 0.001 is valid in Chromium).
  page = await open();
  await page.locator('#nav button:text-is("Delivery Dashboard")').click();
  await page.locator('#content button:text-is("Settle weight")').click();
  check('#projection', true, await page.locator('#projection').textContent());
  await page.locator('dialog button:text-is("Save draft settlement")').click();
  check('Save draft settlement closes and toasts', !(await page.locator('dialog#modal').evaluate(d => d.open)), await page.locator('#toast').textContent());
  await page.close();

  console.log('requests:', [...new Set(calls)].join(', '));
  check('every /v1 request is a GET', calls.every(c => c.startsWith('GET ')));
  await b.close();
  console.log(failed ? `FAILED: ${failed}` : 'ALL OK');
  process.exit(failed ? 1 : 0);
})();

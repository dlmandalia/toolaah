// CR-220 AC8: the built app (vite preview) with the gate fixture and clock; clicks each Overview button and prints #title.
// Run from the repo root: node evidence/CR-220/overview-nav-check.cjs [appUrl]
const { chromium } = require(require('path').resolve('tools/ui-fidelity/node_modules/playwright'));
const fixture = require(require('path').resolve('tools/ui-fidelity/fixtures/v1.json'));
(async () => {
  const b = await chromium.launch(); const ctx = await b.newContext({ timezoneId: 'Asia/Kolkata' });
  const calls = [];
  for (const [label, want] of [['Fix rates','Reference Rate Pending'],['Prepare delivery','Deliveries'],['Review import','Stock'],['Open today','Today']]) {
    const page = await ctx.newPage();
    await page.clock.setFixedTime(new Date('2026-11-07T10:00:00+05:30'));
    await page.route(u => u.pathname.startsWith('/v1/'), r => { calls.push(r.request().method() + ' ' + new URL(r.request().url()).pathname + new URL(r.request().url()).search);
      r.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(fixture[new URL(r.request().url()).pathname]) }); });
    await page.goto(process.argv[2] || 'http://localhost:5173/', { waitUntil: 'networkidle' });
    const cards = await page.locator('#content .grid .stat').allTextContents();
    await page.locator(`#content button:text-is("${label}")`).click();
    const title = await page.locator('#title').textContent();
    console.log(`${label} -> #title "${title}" ${title === want ? 'OK' : 'WRONG'} | cards ${JSON.stringify(cards)} | date ${await page.locator('header .eyebrow').textContent()}`);
    await page.close();
  }
  console.log('requests:', [...new Set(calls)].join(', '));
  await b.close();
})();

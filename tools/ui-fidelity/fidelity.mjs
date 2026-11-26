#!/usr/bin/env node
// kitchen-ui-fidelity-gate: built app vs HTML prototype. Exit 0 = PASS, 1 = FAIL, 2 = setup error.
// Usage: node fidelity.mjs fidelity.config.json [outDir]
import fs from 'node:fs'; import path from 'node:path'; import { pathToFileURL } from 'node:url';
import { chromium } from 'playwright';
import pixelmatch from 'pixelmatch'; import { PNG } from 'pngjs';
import { AxeBuilder } from '@axe-core/playwright';

const cfgPath = process.argv[2]; if (!cfgPath) { console.error('usage: node fidelity.mjs <config.json> [outDir]'); process.exit(2); }
const cfg = JSON.parse(fs.readFileSync(cfgPath, 'utf8'));
const out = path.resolve(process.argv[3] || cfg.outDir || 'fidelity-out'); fs.mkdirSync(path.join(out, 'img'), { recursive: true });
const T = { threshold: 0.1, maxDiffPixelRatio: 0.001, axeFail: ['serious', 'critical'], ...(cfg.thresholds || {}) };
const PROPS = cfg.tokenProps || ['color','background-color','font-family','font-size','font-weight','font-style','line-height','letter-spacing','text-transform',
  'margin-top','margin-right','margin-bottom','margin-left','padding-top','padding-right','padding-bottom','padding-left','gap',
  'border-top-width','border-top-color','border-top-style','border-radius','box-shadow','opacity','width','height'];
// Normalise: no animation, no caret, same font smoothing, no scrollbars.
const NORM = `*,*::before,*::after{animation:none!important;transition:none!important;caret-color:transparent!important;
 -webkit-font-smoothing:antialiased!important;text-rendering:geometricPrecision!important}
 ::-webkit-scrollbar{display:none!important}`;
function url(base, p) {
  if (/^(https?|file):/i.test(String(p || ''))) return p;
  if (/^https?:/i.test(String(base))) return new URL(p || '/', base.endsWith('/') ? base : base + '/').href;
  // File base, resolved from cwd (run from the repo root). Never path.resolve(base, '/'):
  // on Windows that becomes the drive root, so Chromium opens C:\ and #loginForm never appears.
  const dir = path.resolve(base);
  const rel = (!p || p === '/' || p === '\\') ? '' : String(p).replace(/^[\\/]+/, '');
  let file = rel ? path.resolve(dir, rel) : dir;
  if (fs.existsSync(file) && fs.statSync(file).isDirectory()) {
    const idx = path.join(file, 'index.html');
    if (fs.existsSync(idx)) file = idx;
  }
  return pathToFileURL(file).href;
}

async function prep(page, target, screen, state) {
  await page.goto(url(target.base, target.path), { waitUntil: 'networkidle' });
  await page.addStyleTag({ content: NORM });
  await page.evaluate(() => document.fonts.ready);
  for (const a of state.actions || []) {
    const l = a.selector ? page.locator(a.selector).first() : null;
    if (a.do === 'hover') await l.hover(); else if (a.do === 'focus') await l.focus();
    else if (a.do === 'click') await l.click(); else if (a.do === 'fill') await l.fill(a.value ?? '');
    else if (a.do === 'press') await page.keyboard.press(a.key); else if (a.do === 'eval') await page.evaluate(a.js);
    else if (a.do === 'wait') await page.waitForTimeout(a.ms ?? 0); else throw new Error('unknown action ' + a.do);
  }
  if (!(state.actions || []).some(a => a.do === 'hover')) await page.mouse.move(-1, -1);
  const mask = [...(cfg.mask || []), ...(screen.mask || [])].map(s => page.locator(s));
  const png = await page.screenshot({ fullPage: true, animations: 'disabled', caret: 'hide', mask, maskColor: '#FF00FF', scale: 'css' });
  const sels = [...(cfg.tokenSelectors || []), ...(screen.tokenSelectors || [])];
  const tokens = await page.evaluate(({ sels, PROPS }) => Object.fromEntries(sels.map(s => {
    const els = [...document.querySelectorAll(s)];
    return [s, els.map(e => { const cs = getComputedStyle(e), r = e.getBoundingClientRect();
      const o = Object.fromEntries(PROPS.map(p => [p, cs.getPropertyValue(p)]));
      return { ...o, 'box.x': Math.round(r.x) + 'px', 'box.y': Math.round(r.y + scrollY) + 'px' }; })];
  })), { sels, PROPS });
  return { png, tokens };
}

const rows = [], fails = [], tokenRows = [], axeRows = [];
const browser = await chromium.launch(cfg.launch || {});
try {
  for (const bp of cfg.breakpoints || [{ name: 'desktop', width: 1440, height: 900 }]) {
    const ctx = await browser.newContext({ viewport: { width: bp.width, height: bp.height }, deviceScaleFactor: 1,
      reducedMotion: 'reduce', colorScheme: cfg.colorScheme || 'light', locale: 'en-US', timezoneId: 'Asia/Kolkata' });
    for (const screen of cfg.screens) for (const state of screen.states || [{ name: 'default' }]) {
      const id = `${screen.name}__${bp.name}__${state.name}`.replace(/[^\w.-]+/g, '-');
      const page = await ctx.newPage();
      const P = await prep(page, { base: cfg.prototypeBase, path: screen.prototype }, screen, state);
      const A = await prep(page, { base: cfg.appBase, path: screen.app }, screen, state);
      // a11y on the built app in this state
      const axe = await new AxeBuilder({ page }).analyze();
      const bad = axe.violations.filter(v => T.axeFail.includes(v.impact));
      for (const v of bad) axeRows.push(`| ${id} | ${v.impact} | ${v.id} | ${v.nodes.length} | ${v.help} |`);
      await page.close();
      const a = PNG.sync.read(P.png), b = PNG.sync.read(A.png);
      fs.writeFileSync(path.join(out, 'img', id + '.prototype.png'), P.png); fs.writeFileSync(path.join(out, 'img', id + '.app.png'), A.png);
      let ratio = 1, note = '';
      if (a.width !== b.width || a.height !== b.height) note = `size ${a.width}x${a.height} vs ${b.width}x${b.height}`;
      else { const d = new PNG({ width: a.width, height: a.height });
        const n = pixelmatch(a.data, b.data, d.data, a.width, a.height, { threshold: T.threshold, includeAA: false, diffColor: [255, 0, 0] });
        ratio = n / (a.width * a.height); fs.writeFileSync(path.join(out, 'img', id + '.diff.png'), PNG.sync.write(d)); note = `${n} px`; }
      // token diff: exact match, every matched element
      let tm = 0;
      for (const [sel, pe] of Object.entries(P.tokens)) { const ae = A.tokens[sel] || [];
        if (pe.length !== ae.length) { tm++; tokenRows.push(`| ${id} | \`${sel}\` | count | ${pe.length} | ${ae.length} |`); continue; }
        pe.forEach((p, i) => { for (const k of Object.keys(p)) if (p[k] !== ae[i][k]) { tm++; tokenRows.push(`| ${id} | \`${sel}\`[${i}] | ${k} | ${p[k]} | ${ae[i][k]} |`); } }); }
      const pass = !note.startsWith('size') && ratio <= T.maxDiffPixelRatio && tm === 0 && bad.length === 0;
      if (!pass) fails.push(id);
      rows.push(`| ${id} | ${(ratio * 100).toFixed(3)}% (${note}) | ${tm} | ${bad.length} | ${pass ? 'PASS' : '**FAIL**'} |`);
    }
    await ctx.close();
  }
} finally { await browser.close(); }

const verdict = fails.length ? 'FAIL' : 'PASS';
const md = [`# UI fidelity gate: ${verdict}`, '', `Prototype: ${cfg.prototypeBase} | App: ${cfg.appBase} | ${new Date().toISOString()}`,
  `Rules: pixel ratio <= ${T.maxDiffPixelRatio} (pixelmatch threshold ${T.threshold}, AA ignored), 0 token mismatches, 0 axe ${T.axeFail.join('/')}.`, '',
  '| screen__breakpoint__state | pixel diff | token mismatches | axe fails | result |', '|---|---|---|---|---|', ...rows, '',
  '## Token mismatches (prototype vs app)', tokenRows.length ? '| case | selector | prop | prototype | app |\n|---|---|---|---|---|\n' + tokenRows.join('\n') : 'None.', '',
  '## Axe serious/critical (app)', axeRows.length ? '| case | impact | rule | nodes | help |\n|---|---|---|---|---|\n' + axeRows.join('\n') : 'None.', '',
  'Images: `img/<case>.prototype.png`, `.app.png`, `.diff.png` (red = changed pixel).'].join('\n');
fs.writeFileSync(path.join(out, 'report.md'), md + '\n');
console.log(`${verdict}: ${rows.length - fails.length}/${rows.length} cases pass. Report: ${path.join(out, 'report.md')}`);
process.exit(fails.length ? 1 : 0);

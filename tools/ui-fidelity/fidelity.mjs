#!/usr/bin/env node
// kitchen-ui-fidelity-gate: built app vs HTML prototype. Exit 0 = PASS, 1 = FAIL, 2 = setup error.
// Usage: node fidelity.mjs fidelity.config.json [outDir]
// A case that throws (navigation, an action, the screenshot or axe) is recorded as FAIL and the run goes on.
import fs from 'node:fs'; import path from 'node:path'; import { pathToFileURL } from 'node:url';
import { chromium } from 'playwright';
import pixelmatch from 'pixelmatch'; import { PNG } from 'pngjs';
import { AxeBuilder } from '@axe-core/playwright';
import { actionsFor } from './actions.mjs';

const cfgPath = process.argv[2]; if (!cfgPath) { console.error('usage: node fidelity.mjs <config.json> [outDir]'); process.exit(2); }
function setupError(e) { console.error('setup error: ' + (e && e.message || e)); process.exit(2); }
let cfg, fixture = null;
try {
  cfg = JSON.parse(fs.readFileSync(cfgPath, 'utf8'));
  if (!Array.isArray(cfg.screens)) throw new Error('config has no screens array');
  // App-side /v1/* answers, keyed by path: the built app is served with no core behind it.
  if (cfg.appFixture) fixture = JSON.parse(fs.readFileSync(path.resolve(path.dirname(cfgPath), cfg.appFixture), 'utf8'));
} catch (e) { setupError(e); }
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

// App side only: answer same-origin /v1/* from the fixture (404 problem when a path is not in it) and fix
// the clock at cfg.appClock before the app loads. The prototype is a file:// page and never matches.
async function appFixture(page) {
  if (cfg.appClock) await page.clock.setFixedTime(new Date(cfg.appClock));
  if (!fixture || !/^https?:/i.test(String(cfg.appBase))) return;
  const origin = new URL(cfg.appBase).origin;
  await page.route(u => u.origin === origin && u.pathname.startsWith('/v1/'), route => {
    const p = new URL(route.request().url()).pathname;
    if (p in fixture) return route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(fixture[p]) });
    return route.fulfill({ status: 404, contentType: 'application/problem+json', body: JSON.stringify(
      { type: 'urn:toolaah:err:NOT_FOUND', title: 'NOT_FOUND', status: 404, code: 'NOT_FOUND', code_num: 0, trace_id: 'ui-fidelity-fixture' }) });
  });
}

async function prep(page, target, screen, actions) {
  await page.goto(url(target.base, target.path), { waitUntil: 'networkidle' });
  await page.addStyleTag({ content: NORM });
  await page.evaluate(() => document.fonts.ready);
  for (const a of actions) try {
    const l = a.selector ? page.locator(a.selector).first() : null;
    if (a.do === 'hover') await l.hover(); else if (a.do === 'focus') await l.focus();
    else if (a.do === 'click') await l.click(); else if (a.do === 'fill') await l.fill(a.value ?? '');
    else if (a.do === 'press') await page.keyboard.press(a.key); else if (a.do === 'eval') await page.evaluate(a.js);
    else if (a.do === 'wait') await page.waitForTimeout(a.ms ?? 0); else throw new Error('unknown action ' + a.do);
  } catch (e) { throw new Error(`${target.side} ${a.do} ${a.selector || a.key || ''}: ${String(e && e.message || e).split('\n')[0]}`); }
  if (!actions.some(a => a.do === 'hover')) await page.mouse.move(-1, -1);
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
let browser; try { browser = await chromium.launch(cfg.launch || {}); } catch (e) { setupError(e); }
try {
  for (const bp of cfg.breakpoints || [{ name: 'desktop', width: 1440, height: 900 }]) {
    const ctx = await browser.newContext({ viewport: { width: bp.width, height: bp.height }, deviceScaleFactor: 1,
      reducedMotion: 'reduce', colorScheme: cfg.colorScheme || 'light', locale: 'en-US', timezoneId: 'Asia/Kolkata' });
    for (const screen of cfg.screens) for (const state of screen.states || [{ name: 'default' }]) {
      const id = `${screen.name}__${bp.name}__${state.name}`.replace(/[^\w.-]+/g, '-');
      // Detail rows name the case as screen / breakpoint / state, so the results table is the only place with one row per case id.
      const ref = `${screen.name} / ${bp.name} / ${state.name}`;
      const page = await ctx.newPage();
      try {
        const P = await prep(page, { side: 'prototype', base: cfg.prototypeBase, path: screen.prototype }, screen, actionsFor(cfg, state, 'prototype'));
        await appFixture(page);
        const A = await prep(page, { side: 'app', base: cfg.appBase, path: screen.app }, screen, actionsFor(cfg, state, 'app'));
        // a11y on the built app in this state
        const axe = await new AxeBuilder({ page }).analyze();
        const bad = axe.violations.filter(v => T.axeFail.includes(v.impact));
        for (const v of bad) axeRows.push(`| ${ref} | ${v.impact} | ${v.id} | ${v.nodes.length} | ${v.help} |`);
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
          if (pe.length !== ae.length) { tm++; tokenRows.push(`| ${ref} | \`${sel}\` | count | ${pe.length} | ${ae.length} |`); continue; }
          pe.forEach((p, i) => { for (const k of Object.keys(p)) if (p[k] !== ae[i][k]) { tm++; tokenRows.push(`| ${ref} | \`${sel}\`[${i}] | ${k} | ${p[k]} | ${ae[i][k]} |`); } }); }
        const pass = !note.startsWith('size') && ratio <= T.maxDiffPixelRatio && tm === 0 && bad.length === 0;
        if (!pass) fails.push(id);
        rows.push(`| ${id} | ${(ratio * 100).toFixed(3)}% (${note}) | ${tm} | ${bad.length} | ${pass ? 'PASS' : '**FAIL**'} |`);
      } catch (e) {
        const msg = String(e && e.message || e).split('\n')[0].replace(/\|/g, '\\|');
        console.log(`${id}: FAIL (${msg})`);
        // Same row shape as a compared case: ratio 1 (not compared), the error as the note, nothing counted.
        fails.push(id); rows.push(`| ${id} | ${(100).toFixed(3)}% (error: ${msg}) | 0 | 0 | **FAIL** |`);
      } finally { await page.close().catch(() => {}); }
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

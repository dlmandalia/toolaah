// CR-220: per-side action selection (actions.mjs) and fail-and-continue (fidelity.mjs). Run: npm test
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path'; import { fileURLToPath } from 'node:url';
import { actionsFor } from '../actions.mjs';

const GATE = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'fidelity.mjs');
const click = s => ({ do: 'click', selector: s });

test('actions run on both sides when a state has no per-side list', () => {
  const state = { name: 's', actions: [click('#a')] };
  assert.deepEqual(actionsFor({}, state, 'prototype'), [click('#a')]);
  assert.deepEqual(actionsFor({}, state, 'app'), [click('#a')]);
  assert.deepEqual(actionsFor({}, { name: 'none' }, 'app'), []);
});

test('config-level lists run first, on their own side only', () => {
  const cfg = { prototypeActions: [click('#login')], appActions: [click('#app-start')] };
  const state = { name: 's', actions: [click('#a')] };
  assert.deepEqual(actionsFor(cfg, state, 'prototype'), [click('#login'), click('#a')]);
  assert.deepEqual(actionsFor(cfg, state, 'app'), [click('#app-start'), click('#a')]);
  assert.deepEqual(actionsFor({ prototypeActions: [click('#login')] }, state, 'app'), [click('#a')]);
});

test('a state-level per-side list replaces actions for that side only', () => {
  const cfg = { prototypeActions: [click('#login')] };
  const state = { name: 's', actions: [click('#a')], appActions: [click('#b')] };
  assert.deepEqual(actionsFor(cfg, state, 'prototype'), [click('#login'), click('#a')]);
  assert.deepEqual(actionsFor(cfg, state, 'app'), [click('#b')]);
  assert.deepEqual(actionsFor(cfg, { ...state, appActions: [] }, 'app'), []);
  assert.deepEqual(actionsFor(cfg, { name: 's', actions: [click('#a')], prototypeActions: [click('#p')] }, 'prototype'),
    [click('#login'), click('#p')]);
});

const PAGE = `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>t</title></head>
<body><main><h1>Same page</h1><button id="go">Go</button></main></body></html>`;

function tmpDir() { return fs.mkdtempSync(path.join(os.tmpdir(), 'fidelity-test-')); }

function runGate(cfg) {
  const dir = tmpDir();
  fs.writeFileSync(path.join(dir, 'index.html'), PAGE);
  const cfgPath = path.join(dir, 'cfg.json');
  fs.writeFileSync(cfgPath, JSON.stringify({ prototypeBase: dir, appBase: dir,
    breakpoints: [{ name: 'small', width: 400, height: 300 }], tokenSelectors: ['h1', 'button'], ...cfg }));
  const out = path.join(dir, 'out');
  const r = spawnSync(process.execPath, [GATE, cfgPath, out], { encoding: 'utf8' });
  const report = fs.existsSync(path.join(out, 'report.md')) ? fs.readFileSync(path.join(out, 'report.md'), 'utf8') : '';
  return { ...r, report, rows: report.split('\n').filter(l => /^\| \w+__small__/.test(l)) };
}

test('a missing selector fails that case, later cases still run, exit code 1', () => {
  const r = runGate({ screens: [
    { name: 'first', prototype: 'index.html', app: 'index.html', states: [{ name: 'default', actions: [click('#go')] }] },
    { name: 'broken', prototype: 'index.html', app: 'index.html',
      states: [{ name: 'default', actions: [click('#go')], appActions: [{ do: 'hover', selector: '#missing' }] }] },
    { name: 'differs', prototype: 'index.html', app: 'index.html',
      states: [{ name: 'default', appActions: [{ do: 'eval', js: "document.querySelector('main').append(document.createElement('h1'))" }] }] },
    { name: 'last', prototype: 'index.html', app: 'index.html', states: [{ name: 'default' }] },
  ] });
  assert.equal(r.status, 1, r.stderr + r.stdout);
  // One row per case id; token rows name the case as screen / breakpoint / state.
  assert.equal(r.rows.length, 4, r.report);
  assert.match(r.rows[0], /^\| first__small__default \|.*\| PASS \|$/);
  assert.match(r.rows[1], /^\| broken__small__default \| 100\.000% \(error: app hover #missing: .*Timeout.*\) \| 0 \| 0 \| \*\*FAIL\*\* \|$/);
  assert.match(r.rows[2], /^\| differs__small__default \|.*\| [1-9]\d* \| 0 \| \*\*FAIL\*\* \|$/);
  assert.match(r.report, /^\| differs \/ small \/ default \| `h1` \| count \| 1 \| 2 \|$/m);
  assert.match(r.rows[3], /^\| last__small__default \|.*\| PASS \|$/);
  assert.match(r.report, /^# UI fidelity gate: FAIL$/m);
  assert.match(r.stdout, /FAIL: 2\/4 cases pass/);
});

test('all cases passing exits 0', () => {
  const r = runGate({ screens: [{ name: 'only', prototype: 'index.html', app: 'index.html', states: [{ name: 'default' }] }] });
  assert.equal(r.status, 0, r.stderr + r.stdout);
  assert.equal(r.rows.length, 1);
});

test('a bad config is a setup error: exit code 2', () => {
  const dir = tmpDir();
  const bad = path.join(dir, 'bad.json');
  fs.writeFileSync(bad, '{ not json');
  assert.equal(spawnSync(process.execPath, [GATE, bad, path.join(dir, 'out')], { encoding: 'utf8' }).status, 2);
  fs.writeFileSync(bad, JSON.stringify({ prototypeBase: dir }));
  assert.equal(spawnSync(process.execPath, [GATE, bad, path.join(dir, 'out')], { encoding: 'utf8' }).status, 2);
});

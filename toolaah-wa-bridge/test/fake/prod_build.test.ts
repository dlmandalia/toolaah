// CR-123: `npm run build:prod` leaves the test listener and its route out of dist/.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, rmSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';

const PKG = fileURLToPath(new URL('../..', import.meta.url));
const DOCKERFILE = join(PKG, '..', 'deploy', 'images', 'toolaah-wa-bridge', 'Dockerfile');
const DIST = join(PKG, 'dist');
const FAKE_IMPORT = /["'][^"'\n]*\bfake\/[^"'\n]*["']/;

function files(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? files(join(dir, e.name)) : [join(dir, e.name)],
  );
}

test('build:prod output has no dist/fake, no /v1/test/clock, no startTestListener and no fake/ import', (t) => {
  // `node --test` also collects dist/**/*.test.js (src/live/live.test.ts compiles there and
  // cannot run from dist), so a dist/ this test creates is removed again.
  if (!existsSync(DIST)) t.after(() => rmSync(DIST, { recursive: true, force: true }));
  const r = spawnSync('npm', ['run', 'build:prod'], {
    cwd: PKG,
    encoding: 'utf8',
    shell: process.platform === 'win32',
  });
  assert.equal(r.status, 0, `npm run build:prod failed:\n${r.stdout}\n${r.stderr}`);
  assert.equal(existsSync(join(DIST, 'fake')), false);
  // CR-126: the test-image entry point starts the listener, so prod output drops it too.
  assert.equal(existsSync(join(DIST, 'main.js')), false, 'build:prod left dist/main.js');
  // CR-209: the production entry point stays.
  assert.equal(existsSync(join(DIST, 'prod.js')), true, 'build:prod has no dist/prod.js');
  const out = files(DIST);
  assert.ok(out.some((f) => f.endsWith('.js')), 'build:prod emitted JavaScript');
  for (const f of out) {
    const text = readFileSync(f, 'utf8');
    assert.ok(!text.includes('/v1/test/clock'), `${f} names /v1/test/clock`);
    assert.ok(!text.includes('startTestListener'), `${f} names startTestListener`);
    assert.doesNotMatch(text, FAKE_IMPORT, `${f} has a fake/ import specifier`);
  }
});

test('the production Dockerfile builds with build:prod and starts dist/prod.js (CR-209, #798)', () => {
  const text = readFileSync(DOCKERFILE, 'utf8');
  assert.match(text, /^RUN npm run build:prod && npm prune --omit=dev$/m);
  assert.doesNotMatch(text, /npm run build(?!:prod)/, 'a bare npm run build');
  assert.match(text, /^ENTRYPOINT \["node", "\/app\/dist\/prod\.js"\]$/m);
  assert.doesNotMatch(text, /dist\/main\.js"/);
});

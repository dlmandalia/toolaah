// U3.03 Playwright config. Two projects:
//   flows            the three e2e flows against a running UI + core (npm test)
//   prototype-names  checks every element name in lib/names.mjs exists in
//                    design/prototype/screens/index.html (npm run names)
// Flows mutate shared stack state, so they run serially in one worker.
import { defineConfig, devices } from '@playwright/test';

export default defineConfig({
  testDir: '.',
  fullyParallel: false,
  workers: 1,
  retries: 0,
  forbidOnly: true,
  timeout: 60_000,
  expect: { timeout: 5_000 },
  reporter: [['list']],
  use: {
    ...devices['Desktop Chrome'],
    trace: 'retain-on-failure',
    actionTimeout: 5_000,
    navigationTimeout: 10_000,
    // Optional: point at an already installed Chromium when the pinned
    // browser build cannot be downloaded on this host.
    launchOptions: process.env.U3_03_CHROMIUM
      ? { executablePath: process.env.U3_03_CHROMIUM }
      : {},
  },
  outputDir: 'test-results',
  projects: [
    { name: 'flows', testMatch: 'specs/*.spec.mjs' },
    { name: 'prototype-names', testMatch: 'names/*.spec.mjs' },
  ],
});

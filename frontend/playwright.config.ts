// Browser tests of the built map against `vite preview`; every API answer is mocked in the page.
import { existsSync } from 'node:fs'
import { defineConfig } from '@playwright/test'

// Use an installed Chrome when there is one instead of downloading a second
// browser; fall back to Playwright's managed Chromium otherwise.
const systemChrome = process.env.PLAYWRIGHT_CHROME
  ?? (existsSync('/usr/bin/google-chrome') ? '/usr/bin/google-chrome' : undefined)
// Two checkouts on one machine test side by side when each names its own preview port.
const previewPort = Number(process.env.E2E_PORT ?? 4173)

export default defineConfig({
  testDir: './e2e',
  outputDir: './test-results',
  fullyParallel: false,
  workers: 1,
  retries: 0,
  timeout: 20_000,
  expect: { timeout: 10_000 },
  forbidOnly: !!process.env.CI,
  reporter: process.env.CI ? 'github' : 'list',
  use: {
    baseURL: `http://127.0.0.1:${previewPort}`,
    browserName: 'chromium',
    viewport: { width: 1280, height: 720 },
    deviceScaleFactor: 1,
    contextOptions: { reducedMotion: 'reduce' },
    screenshot: 'only-on-failure',
    trace: 'retain-on-failure',
    video: 'off',
    // A fake microphone answers getUserMedia without a prompt (e2e/media.spec.ts).
    launchOptions: { executablePath: systemChrome, args: ['--use-fake-device-for-media-stream', '--use-fake-ui-for-media-stream'] },
  },
  webServer: {
    command: `npx vite preview --outDir dist.check --host 127.0.0.1 --port ${previewPort} --strictPort`,
    url: `http://127.0.0.1:${previewPort}`,
    // Never attach to a preview started from another checkout. --strictPort
    // then turns an occupied port into a visible test failure.
    reuseExistingServer: false,
    timeout: 30_000,
  },
})

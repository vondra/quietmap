// The whole app's configuration for its tests: binaries, trees and services that are never reached
// unless a test names its own (no year has a heatmap), no Stay22 call (a fake account), no sign-in.
import type { AppConfig } from '../app.ts'

export function testAppConfig(overrides: Partial<AppConfig> = {}): AppConfig {
  return {
    popupBin: '/nonexistent/qm-popup',
    rasterBin: '/nonexistent/qm-raster',
    preparedDir: '/nonexistent',
    years: ['2026'],
    popupConcurrency: 1,
    tilesDir: '/nonexistent',
    basemapDir: null,
    noIndex: false,
    photonUrl: 'http://127.0.0.1:9',
    valhallaUrl: 'http://127.0.0.1:9',
    stay22: { aid: 'test-aid', apiKey: 'test-key' },
    accounts: null,
    ...overrides,
  }
}

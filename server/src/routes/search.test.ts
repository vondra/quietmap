// The search route against a fake Photon: a house-number result carries the address mark the popup opens
// the building beside it by; a named place does not.
import assert from 'node:assert/strict'
import { createServer } from 'node:http'
import type { AddressInfo } from 'node:net'
import { tmpdir } from 'node:os'
import test from 'node:test'
import { buildApp } from '../app.ts'

const FEATURES = [
  { properties: { osm_key: 'place', osm_value: 'house', housenumber: '12', street: 'Fixture Street', city: 'Fixture City' },
    geometry: { coordinates: [14.1639, 49.8486] } },
  { properties: { osm_key: 'place', osm_value: 'city', name: 'Haifa', country: 'Israel' },
    geometry: { coordinates: [34.989, 32.794] } },
]

test('a house-number result is marked as an address, a named place is not', async (t) => {
  const photon = createServer((_, response) => {
    response.setHeader('content-type', 'application/json')
    response.end(JSON.stringify({ features: FEATURES }))
  })
  await new Promise<void>(resolve => photon.listen(0, '127.0.0.1', resolve))
  t.after(() => photon.close())
  const app = await buildApp({
    popupBin: '/nonexistent/qm-popup', rasterBin: '/nonexistent/qm-raster', preparedDir: '/nonexistent',
    years: ['2026'], popupConcurrency: 1, tilesDir: tmpdir(), basemapDir: null, noIndex: false,
    photonUrl: `http://127.0.0.1:${(photon.address() as AddressInfo).port}`, valhallaUrl: 'http://127.0.0.1:9',
    stay22: { aid: 'test-aid', apiKey: 'test-key' }, accounts: null,
  })
  t.after(() => app.close())
  const response = await app.inject('/api/search?q=fixture')
  assert.deepEqual(response.json(), [
    { display_name: 'Fixture Street 12', secondary: 'Fixture City', lat: 49.8486, lon: 14.1639, address: true },
    { display_name: 'Haifa', secondary: 'Israel', lat: 32.794, lon: 34.989 },
  ])
})

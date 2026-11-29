// The surroundings layer's route against a fake `qm-popup`: the arguments it is given
// for each quantity, a tile with no level, the tiles it refuses, and a failed drawing.
import assert from 'node:assert/strict'
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import test, { after } from 'node:test'
import Fastify from 'fastify'
import { surroundingsTilesRoutes } from './surroundings-tiles.ts'

const dir = mkdtempSync(join(tmpdir(), 'surroundings-route-test-'))
after(() => rmSync(dir, { recursive: true, force: true }))
for (const archive of ['total.b3.pmtiles', 'lden-total.b3.pmtiles']) writeFileSync(join(dir, archive), '')

async function app(t: test.TestContext) {
  const built = Fastify()
  await built.register(surroundingsTilesRoutes, {
    popupBin: join(import.meta.dirname, '..', 'test-fixtures', 'fake-qm-popup.ts'),
    preparedDir: '/prepared-release',
    year: '2026',
    tilesDir: dir,
  })
  t.after(() => built.close())
  return built
}

test('a tile is drawn from the quantity\'s archive of the total and kept a day', async (t) => {
  const server = await app(t)
  for (const [layer, total, metric] of [['surroundings', 'total', 'nden'], ['lden-surroundings', 'lden-total', 'lden']]) {
    const response = await server.inject(`/api/tiles/b3/${layer}/13/4424/2772.bin`)
    assert.equal(response.statusCode, 200, layer)
    assert.equal(response.headers['content-encoding'], 'br')
    assert.equal(response.headers['cache-control'], 'public, max-age=86400')
    assert.equal(response.headers['access-control-allow-origin'], '*')
    assert.deepEqual(JSON.parse(response.rawPayload.toString()), [
      'surroundings-tile', '--prepared', '/prepared-release', '--year', '2026', '--archive', join(dir, `${total}.b3.pmtiles`), '--metric', metric,
      '--z', '13', '--x', '4424', '--y', '2772',
    ])
  }
})

test('a tile with no level is an empty body, kept as long', async (t) => {
  const response = await (await app(t)).inject('/api/tiles/b3/surroundings/4/7/5.bin')
  assert.equal(response.statusCode, 200)
  assert.equal(response.rawPayload.length, 0)
  assert.equal(response.headers['content-encoding'], undefined)
  assert.equal(response.headers['cache-control'], 'public, max-age=86400')
})

test('builds, zooms and positions without a tile are refused before drawing', async (t) => {
  const server = await app(t)
  assert.equal((await server.inject('/api/tiles/b4/surroundings/13/0/0.bin')).statusCode, 404)
  assert.equal((await server.inject('/api/tiles/latest/surroundings/13/0/0.bin')).statusCode, 404)
  for (const tile of ['14/0/0', '1/0/0', '13/8192/0', '13/0/-1', '13/0.5/0']) {
    assert.equal((await server.inject(`/api/tiles/b3/surroundings/${tile}.bin`)).statusCode, 400, tile)
  }
})

test('a failed drawing answers 500, uncached', async (t) => {
  const response = await (await app(t)).inject('/api/tiles/b3/lden-surroundings/13/9/0.bin')
  assert.equal(response.statusCode, 500)
  assert.equal(response.headers['cache-control'], 'no-store')
})

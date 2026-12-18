// The streamed popup route against a fake `qm-popup`: line order and flushing, validation, error
// lines, killed children on disconnect and timeout, and the full queue.
import assert from 'node:assert/strict'
import { mkdtemp, readFile, rm, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { request as httpRequest, type IncomingMessage } from 'node:http'
import { createGunzip } from 'node:zlib'
import test, { after } from 'node:test'
import { buildApp, type AppConfig } from '../app.ts'
import { acceptsGzip } from './popup.ts'
import { testAppConfig } from '../test-fixtures/app-config.ts'

const FAKE_POPUP = join(import.meta.dirname, '..', 'test-fixtures', 'fake-qm-popup.ts')
const PREPARED = '/prepared-release'
const scratch = await mkdtemp(join(tmpdir(), 'popup-route-test-'))
after(() => rm(scratch, { recursive: true, force: true }))

function config(overrides: Partial<AppConfig> = {}): AppConfig {
  return testAppConfig({ popupBin: FAKE_POPUP, preparedDir: PREPARED, years: ['2026', '2025'], popupConcurrency: 2, tilesDir: scratch, ...overrides })
}

/** A listening app (streaming needs a real socket, `inject` buffers the whole reply). Requests
 *  use one connection each and no pool, so an abort closes exactly its own connection. */
async function listen(t: test.TestContext, overrides: Partial<AppConfig> = {}, popupTimeoutMs?: number) {
  const app = await buildApp(config(overrides), { popupTimeoutMs })
  t.after(() => app.close())
  const address = await app.listen({ port: 0, host: '127.0.0.1' })
  return (query: string, signal?: AbortSignal, acceptEncoding: string | null = 'gzip, br') => new Promise<IncomingMessage>((resolve, reject) => {
    const headers: Record<string, string> = acceptEncoding === null ? {} : { 'accept-encoding': acceptEncoding }
    const request = httpRequest(`${address}/api/popup?${query}`, {
      agent: false,
      signal,
      headers,
    }, resolve)
    request.on('error', reject)
    request.end()
  })
}

type Line = { value: Record<string, unknown> }

function decoded(response: IncomingMessage): NodeJS.ReadableStream {
  return response.headers['content-encoding'] === 'gzip' ? response.pipe(createGunzip()) : response
}

/** Reads the streamed lines, handing each to `onLine` the moment it arrives. With `stopAfter` it
 *  returns once that many arrived and leaves the connection open (the click keeps computing). */
function lines(response: IncomingMessage, stopAfter = Infinity, onLine: (line: Line) => void = () => {}): Promise<Line[]> {
  return new Promise((resolve, reject) => {
    const read: Line[] = []
    let pending = ''
    let settled = false
    const settle = (error?: Error) => {
      if (settled) return
      settled = true
      if (error) reject(error)
      else resolve(read)
    }
    const source = decoded(response)
    source.setEncoding('utf8')
    source.on('data', (chunk: string) => {
      pending += chunk
      for (let newline = pending.indexOf('\n'); newline >= 0; newline = pending.indexOf('\n')) {
        const line = { value: JSON.parse(pending.slice(0, newline)) }
        pending = pending.slice(newline + 1)
        read.push(line)
        onLine(line)
      }
      if (read.length >= stopAfter) settle()
    })
    source.on('end', () => settle(pending === '' ? undefined : new Error('the stream ended inside a line')))
    source.on('error', (error) => settle(error))
    if (source !== response) response.on('error', (error) => settle(error))
  })
}

async function text(response: IncomingMessage): Promise<string> {
  const source = decoded(response)
  source.setEncoding('utf8')
  let body = ''
  for await (const chunk of source) body += chunk
  return body
}

function running(pid: number): boolean {
  try {
    process.kill(pid, 0)
    return true
  } catch {
    return false
  }
}

/** Reads a `lat=7` click, whose child writes its final update only once the client has read the
 *  first: a first line the server holds back leaves the child waiting until the time limit kills it,
 *  and the click ends with that error. */
function linesEachReadBeforeTheNextIsWritten(response: IncomingMessage): Promise<Line[]> {
  return lines(response, Infinity, ({ value }) => {
    if (value.seq === 1 && running(value.pid as number)) process.kill(value.pid as number, 'SIGUSR2')
  })
}

async function eventually(condition: () => boolean, what: string): Promise<void> {
  const deadline = Date.now() + 3000
  while (!condition()) {
    if (Date.now() > deadline) assert.fail(`timed out waiting until ${what}`)
    await new Promise((resolve) => setTimeout(resolve, 20))
  }
}

test('acceptsGzip parses Accept-Encoding tokens and q-values strictly', () => {
  assert.equal(acceptsGzip(undefined), false)
  assert.equal(acceptsGzip(''), false)
  assert.equal(acceptsGzip('identity'), false)
  assert.equal(acceptsGzip('br, deflate'), false)
  assert.equal(acceptsGzip('notgzip'), false)
  assert.equal(acceptsGzip('gzip;q=0'), false)
  assert.equal(acceptsGzip('br, gzip; q=0.0'), false)
  assert.equal(acceptsGzip('gzip;q=abc'), false)
  assert.equal(acceptsGzip('gzip, br'), true)
  assert.equal(acceptsGzip('br, GZIP;q=0.5'), true)
})

test('each update is its own line, gzipped per line and flushed the moment the child writes it', async (t) => {
  const popup = await listen(t)
  const response = await popup('lat=7.5&lon=14.25')
  assert.equal(response.statusCode, 200)
  assert.equal(response.headers['content-type'], 'application/x-ndjson; charset=utf-8')
  assert.equal(response.headers['cache-control'], 'no-store, no-transform')
  assert.equal(response.headers['x-accel-buffering'], 'no')
  assert.equal(response.headers['vary'], 'Accept-Encoding')
  assert.equal(response.headers['content-encoding'], 'gzip')
  // Z_SYNC_FLUSH must deliver line 1 while the child has not yet written line 2.
  const read = await linesEachReadBeforeTheNextIsWritten(response)
  assert.deepEqual(read.map(({ value }) => value.error ?? [value.seq, value.partial]), [[1, true], [2, false]])
  assert.deepEqual(read[0].value.argv, ['--prepared', PREPARED, '--year', '2026', '--lat', '7.5', '--lon', '14.25'])
})

test('clients that do not accept gzip receive plain uncompressed NDJSON flushed per line', async (t) => {
  const popup = await listen(t)
  for (const encoding of [null, 'gzip;q=0', 'identity']) {
    const response = await popup('lat=7.5&lon=14.25', undefined, encoding)
    assert.equal(response.statusCode, 200)
    assert.equal(response.headers['content-encoding'], undefined, String(encoding))
    assert.equal(response.headers['vary'], 'Accept-Encoding', String(encoding))
    const read = await linesEachReadBeforeTheNextIsWritten(response)
    assert.deepEqual(read.map(({ value }) => value.error ?? value.seq), [1, 2], String(encoding))
  }
})

test('a click may name a configured year; longitude wraps into -180..180', async (t) => {
  const popup = await listen(t)
  const cases: [string, string, string][] = [
    ['lat=1&lon=190&year=2025', '2025', '-170'],
    ['lat=1&lon=180', '2026', '-180'],
    ['lat=1&lon=-540.5', '2026', '179.5'],
    ['lat=1&lon=-15.6118', '2026', '-15.6118'],
  ]
  for (const [query, year, lon] of cases) {
    const [first] = await lines(await popup(query))
    assert.deepEqual((first.value.argv as string[]).slice(2), ['--year', year, '--lat', '1', '--lon', lon], query)
  }
})

test('an opened row asks the popup for its parts\' sound path, and an opened piece for its rays', async (t) => {
  const popup = await listen(t)
  const [first] = await lines(await popup('lat=1&lon=14&source=9e478fec839d6d5f,00000000000000aa'))
  assert.deepEqual((first.value.argv as string[]).slice(2),
    ['--year', '2026', '--lat', '1', '--lon', '14', '--source', '9e478fec839d6d5f,00000000000000aa'])
  const [piece] = await lines(await popup('lat=1&lon=14&source=9e478fec839d6d5f&piece=23'))
  assert.deepEqual((piece.value.argv as string[]).slice(2),
    ['--year', '2026', '--lat', '1', '--lon', '14', '--source', '9e478fec839d6d5f', '--piece', '23'])
})

test('a house-number result asks the popup for the building beside it, its opened rows too', async (t) => {
  const popup = await listen(t)
  const [first] = await lines(await popup('lat=1&lon=14&address=1'))
  assert.deepEqual((first.value.argv as string[]).slice(2), ['--year', '2026', '--lat', '1', '--lon', '14', '--address', '1'])
  const [row] = await lines(await popup('lat=1&lon=14&address=1&source=9e478fec839d6d5f'))
  assert.deepEqual((row.value.argv as string[]).slice(2),
    ['--year', '2026', '--lat', '1', '--lon', '14', '--address', '1', '--source', '9e478fec839d6d5f'])
})

test('an invalid point or year, or a HEAD request, is refused before anything runs', async (t) => {
  const app = await buildApp(config())
  t.after(() => app.close())
  for (const [query, message] of [
    ['lon=14', /^lat must be/],
    ['lat=abc&lon=14', /^lat must be/],
    ['lat=&lon=14', /^lat must be/],
    ['lat=0x10&lon=14', /^lat must be/],
    ['lat=85.1&lon=14', /^lat must be a number within ±85.05$/],
    ['lat=-90&lon=14', /^lat must be/],
    ['lat=1e400&lon=14', /^lat must be/],
    ['lat=50', /^lon must be/],
    ['lat=50&lon=Infinity', /^lon must be/],
    ['lat=50&lon=14&year=1999', /^year must be one of 2026, 2025$/],
    ['lat=50&lon=14&year=', /^year must be one of/],
    ['lat=50&lon=14&address=0', /^address must be 1$/],
    ['lat=50&lon=14&address=', /^address must be 1$/],
    ['lat=50&lon=14&source=all', /^source must be/],
    ['lat=50&lon=14&source=9E478FEC839D6D5F', /^source must be/],
    ['lat=50&lon=14&source=', /^source must be/],
    ['lat=50&lon=14&piece=1', /^piece must be/],
    ['lat=50&lon=14&source=9e478fec839d6d5f&piece=24', /^piece must be/],
    ['lat=50&lon=14&source=9e478fec839d6d5f&piece=01', /^piece must be/],
  ] as const) {
    const response = await app.inject(`/api/popup?${query}`)
    assert.equal(response.statusCode, 400, query)
    assert.match(response.json().error, message, query)
  }
  assert.equal((await app.inject({ method: 'HEAD', url: '/api/popup?lat=1&lon=14' })).statusCode, 404)
})

test('a failing child ends the stream with one error line that names no path', async (t) => {
  const popup = await listen(t)
  const body = await text(await popup('lat=2&lon=14'))
  const [first, error, ...rest] = body.trimEnd().split('\n').map((line) => JSON.parse(line))
  assert.equal(first.partial, true)
  // The visitor's line: the failure in words, never the child's stderr or a path.
  assert.deepEqual(error, { error: 'The noise computation failed.' })
  assert.deepEqual(rest, [])
})

test('a child that stops without a final update, or writes no update, fails', async (t) => {
  const popup = await listen(t)
  for (const query of ['lat=4&lon=14', 'lat=5&lon=14']) {
    const read = await lines(await popup(query))
    assert.deepEqual(read.at(-1)!.value, { error: 'The noise computation failed.' }, query)
    assert.ok(read.slice(0, -1).every((line) => line.value.partial === true), query)
  }
})

test('a binary that cannot start answers an error line', async (t) => {
  const popup = await listen(t, { popupBin: join(scratch, 'no-such-binary') })
  const read = await lines(await popup('lat=1&lon=14'))
  assert.deepEqual(read.map((line) => line.value), [{ error: 'The noise computation failed.' }])
})

test('a client that disconnects has its child killed', async (t) => {
  const popup = await listen(t)
  const controller = new AbortController()
  const [first] = await lines(await popup('lat=3&lon=14', controller.signal), 1)
  const pid = first.value.pid as number
  assert.ok(running(pid))
  controller.abort()
  await eventually(() => !running(pid), `child ${pid} is gone`)
})

test('a child running past the time limit is killed and answers an error', async (t) => {
  // Long enough for the child to start and write its first update on a loaded host.
  const popup = await listen(t, {}, 3000)
  const read = await lines(await popup('lat=3&lon=14'))
  assert.equal(read.length, 2)
  assert.deepEqual(read[1].value, { error: 'The noise computation took too long.' })
  await eventually(() => !running(read[0].value.pid as number), 'the child is gone')
})

test('a full queue answers 503 at once; a click that leaves the queue never starts', async (t) => {
  const spawnLog = join(scratch, 'spawned')
  process.env.FAKE_POPUP_SPAWN_LOG = spawnLog
  t.after(() => { delete process.env.FAKE_POPUP_SPAWN_LOG })
  const popup = await listen(t, { popupConcurrency: 1 })
  const controllers = Array.from({ length: 3 }, () => new AbortController())
  // One click computes, two wait (two per slot).
  const running1 = await popup('lat=3.1&lon=14', controllers[0].signal)
  const [first] = await lines(running1, 1)
  const queued2 = popup('lat=3.2&lon=14', controllers[1].signal)
  const queued3 = popup('lat=3.3&lon=14', controllers[2].signal)
  await new Promise((resolve) => setTimeout(resolve, 100))
  const refused = await popup('lat=3.4&lon=14')
  assert.equal(refused.statusCode, 503)
  assert.equal(refused.headers['retry-after'], '1')
  assert.deepEqual(JSON.parse(await text(refused)), { error: 'The noise service is busy. Try again in a moment.' })

  // The third leaves while waiting; the first leaves while computing: the second takes the slot.
  controllers[2].abort()
  await assert.rejects(queued3)
  controllers[0].abort()
  await eventually(() => !running(first.value.pid as number), 'the first child is gone')
  const [second] = await lines(await queued2, 1)
  assert.deepEqual(second.value.center, [3.2, 14])
  controllers[1].abort()
  await eventually(() => !running(second.value.pid as number), 'the second child is gone')
  // Only the first two ever started: neither the refused nor the abandoned click.
  assert.deepEqual((await readFile(spawnLog, 'utf8')).trimEnd().split('\n'), ['3.1', '3.2'])
})

test('a year-matched heatmap manifest passes resolved per-layer archives for surroundings; another year omits them', async (t) => {
  const tiles = await mkdtemp(join(tmpdir(), 'popup-surr-tiles-'))
  t.after(() => rm(tiles, { recursive: true, force: true }))
  const layers: Record<string, { file: string; build: string }> = {
    total: { file: 'total.b193.pmtiles', build: 'b193' },
    road: { file: 'road.b193.pmtiles', build: 'b193' },
    railway: { file: 'railway.b193.pmtiles', build: 'b193' },
    industrial: { file: 'industrial.b193.pmtiles', build: 'b193' },
    building: { file: 'building.b193.pmtiles', build: 'b193' },
    ship: { file: 'ship.b193.pmtiles', build: 'b193' },
    aircraft: { file: 'aircraft.b193.pmtiles', build: 'b193' },
    // Different build id for lden-total to verify per-layer archive resolution rather than manifest.build.
    'lden-total': { file: 'lden-total.b190.pmtiles', build: 'b190' },
    'lden-road': { file: 'lden-road.b190.pmtiles', build: 'b190' },
    'lden-railway': { file: 'lden-railway.b190.pmtiles', build: 'b190' },
    'lden-industrial': { file: 'lden-industrial.b190.pmtiles', build: 'b190' },
    'lden-building': { file: 'lden-building.b190.pmtiles', build: 'b190' },
    'lden-ship': { file: 'lden-ship.b190.pmtiles', build: 'b190' },
    'lden-aircraft': { file: 'lden-aircraft.b190.pmtiles', build: 'b190' },
  }
  await writeFile(join(tiles, 'current.json'), JSON.stringify({
    year: '2026',
    hm3_version: 7,
    build: 'b193',
    zoom: 13,
    layers,
  }))
  const popup = await listen(t, { tilesDir: tiles })
  for (const zoom of [12, 13]) {
    await writeFile(join(tiles, 'current.json'), JSON.stringify({
      year: '2026',
      hm3_version: 7,
      build: 'b193',
      zoom,
      layers,
    }))
    const [matched] = await lines(await popup('lat=1.5&lon=14.25&year=2026'))
    assert.deepEqual(matched.value.argv, [
      '--prepared', PREPARED, '--year', '2026', '--lat', '1.5', '--lon', '14.25',
      '--surroundings-nden', join(tiles, 'total.b193.pmtiles'),
      '--surroundings-lden', join(tiles, 'lden-total.b190.pmtiles'),
      '--surroundings-zoom', String(zoom),
    ], `zoom=${zoom}`)
  }
  const [otherYear] = await lines(await popup('lat=1.5&lon=14.25&year=2025'))
  assert.deepEqual(otherYear.value.argv, [
    '--prepared', PREPARED, '--year', '2025', '--lat', '1.5', '--lon', '14.25',
  ])
  const [sourceRun] = await lines(await popup('lat=1.5&lon=14.25&year=2026&source=9e478fec839d6d5f'))
  assert.deepEqual(sourceRun.value.argv, [
    '--prepared', PREPARED, '--year', '2026', '--lat', '1.5', '--lon', '14.25',
    '--source', '9e478fec839d6d5f',
  ])
  // Out-of-range manifest zooms (below 12 or above 13) omit surroundings rather than failing qm-popup.
  for (const zoom of [11, 14, 256]) {
    await writeFile(join(tiles, 'current.json'), JSON.stringify({
      year: '2026',
      hm3_version: 7,
      build: 'b193',
      zoom,
      layers,
    }))
    const [badZoom] = await lines(await popup('lat=1.5&lon=14.25&year=2026'))
    assert.deepEqual(badZoom.value.argv, [
      '--prepared', PREPARED, '--year', '2026', '--lat', '1.5', '--lon', '14.25',
    ], `zoom=${zoom}`)
  }
})

test('a clean exit with stderr warnings still succeeds and logs the warning on the server', async (t) => {
  const warnings: { payload: unknown; message?: string }[] = []
  const app = await buildApp(config())
  app.addHook('onRequest', (request, _reply, done) => {
    request.log.warn = ((payload: unknown, message?: string) => {
      warnings.push({ payload, message })
    }) as typeof request.log.warn
    done()
  })
  t.after(() => app.close())
  const address = await app.listen({ port: 0, host: '127.0.0.1' })
  const response = await new Promise<IncomingMessage>((resolve, reject) => {
    const req = httpRequest(`${address}/api/popup?lat=6&lon=14`, { agent: false }, resolve)
    req.on('error', reject)
    req.end()
  })
  assert.equal(response.statusCode, 200)
  const read = await lines(response)
  assert.deepEqual(read.map((line) => line.value.partial), [true, false])
  assert.equal(warnings.length, 1)
  assert.equal(warnings[0].message, 'popup warning')
  assert.match(String((warnings[0].payload as { stderr?: string }).stderr), /surroundings archive missing/)
})

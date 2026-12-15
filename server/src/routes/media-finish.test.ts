// The finishing of an upload in parts, against a real SQLite file and media directory: the whole body
// read and rebuilt outside the database's lock while the server answers its other requests, one
// finishing of an upload at a time, among the four bodies of takes without an account read at once;
// kept only if its upload still stands, by its row: not one begun anew under its id, nor an account's
// deleted meanwhile; a FLAC sent whole refused unread, and one that holds other samples, another rate
// or more seconds than its upload may, before any of it is rebuilt.
import assert from 'node:assert/strict'
import { existsSync, readFileSync, readdirSync } from 'node:fs'
import { request as httpRequest, type ClientRequest, type IncomingMessage } from 'node:http'
import type { AddressInfo } from 'node:net'
import { join } from 'node:path'
import { Readable } from 'node:stream'
import test from 'node:test'
import { DEVICE, ORIGIN, PLACE, TAKEN_AT, flacAndWav, id, noise, pointAndTime, server, wav } from '../test-fixtures/media-routes.ts'
import { wavFileOfFlac } from '../media/flac.ts'

const device = (name = DEVICE) => ({ origin: ORIGIN, 'x-quietmap-device': name })
const turn = () => new Promise(resolve => setImmediate(resolve))
/** A minute of noise at 48 kHz: its rebuilding takes the server many turns. */
const MINUTE = 48_000 * 60

test('while a take is rebuilt the server answers its other requests, and a second finishing of it waits', async (t) => {
  const { app, signIn, sendPart, sendInParts, media } = await server(t)
  const owner = signIn('owner@example.org')
  const { flac, wav: recording } = await flacAndWav(noise(MINUTE, 40))
  const samples = { 'content-type': 'audio/flac', 'x-quietmap-samples': String(MINUTE) }
  const order: string[] = []
  const finished = sendInParts(owner, 1, flac, flac.length, samples).then(answer => (order.push('kept'), answer))
  // Once its last part is in and its WAV is being written:
  while (!existsSync(join(media, '..', 'accounts.sqlite-uploads')) || !readdirSync(join(media, '..', 'accounts.sqlite-uploads')).some(name => name.endsWith('.rebuilt'))) await turn()
  const [listed, again] = await Promise.all([
    app.inject({ url: `/api/media?lat=${PLACE.lat}&lng=${PLACE.lng}`, headers: { cookie: owner.cookie } }).then(answer => (order.push('listed'), answer)),
    sendPart(owner, 1, flac, flac.length, 0, samples),
  ])
  assert.deepEqual([listed.statusCode, again.statusCode, again.headers['retry-after']], [200, 503, '1'])
  assert.equal((await finished).statusCode, 200)
  assert.deepEqual(order, ['listed', 'kept'])
  assert.deepEqual(readFileSync(join(media, '1', `${id(1)}.wav`)), recording)
  assert.deepEqual(readdirSync(join(media, '..', 'accounts.sqlite-uploads')), [])
  assert.equal((await sendPart(owner, 1, flac, flac.length, 0, samples)).statusCode, 200)
})

test('an account deleted while its take is rebuilt keeps nothing of it', async (t) => {
  const { store, signIn, sendInParts, media, uploads } = await server(t)
  const owner = signIn('owner@example.org')
  const { flac } = await flacAndWav(noise(MINUTE, 40))
  const finished = sendInParts(owner, 1, flac, flac.length, { 'content-type': 'audio/flac', 'x-quietmap-samples': String(MINUTE) })
  while (!readdirSync(uploads).some(name => name.endsWith('.rebuilt'))) await turn()
  store.deleteUser(1)
  const answer = await finished
  assert.deepEqual([answer.statusCode, answer.headers['upload-offset']], [409, '0'])
  assert.deepEqual([readdirSync(uploads), existsSync(join(media, '1'))], [[], false])
})

test('a finishing part, an empty one too, is among the four bodies of takes without an account read at once', async (t) => {
  const { app, store, sendPart, anonymous } = await server(t)
  // The parts admitted to their bodies' reading: past every check of their headers.
  let admitted = 0
  app.addHook('preParsing', async (_request, _reply, payload) => {
    admitted++
    return payload
  })
  await app.listen({ port: 0, host: '127.0.0.1' })
  const { port } = app.server.address() as AddressInfo
  const recording = wav(1)
  const open: ClientRequest[] = []
  /** A part of 1,000 bytes begun and never ended. */
  const begin = (k: number) => new Promise<IncomingMessage>(resolve => {
    const request = httpRequest({ host: '127.0.0.1', port, method: 'PATCH', path: `/api/media/anonymous/${id(k)}`, agent: false, headers: {
      ...device(id(500 + k)), 'content-type': 'audio/wav', 'content-length': '1000', 'upload-offset': '0', 'upload-length': String(recording.length), 'x-quietmap-media': pointAndTime(),
    } }, response => {
      response.resume()
      resolve(response)
    })
    request.on('error', () => {})
    request.write(Buffer.alloc(10))
    open.push(request)
  })
  for (let k = 0; k < 5; k++) assert.equal((await sendPart(device(id(500 + k)), k, recording, 0, 0)).statusCode, 204)
  // The fifth device's take has every byte in, and nobody finished it.
  const whole = store.media.addUploadPart({ id: id(4), userId: null, device: id(504), bodyBytes: recording.length, keptBytes: recording.length }, 0, recording, Date.now())
  assert.ok(typeof whole === 'object' && 'serial' in whole)
  admitted = 0
  for (let k = 0; k < 4; k++) void begin(k)
  // A request left open would keep the server's close, and so the test, waiting for ever: they end
  // here whatever is asserted.
  try {
    while (admitted < 4) await new Promise(resolve => setTimeout(resolve, 10))
    const busy = await sendPart(device(id(504)), 4, recording, recording.length, 0)
    assert.deepEqual([busy.statusCode, Number(busy.headers['retry-after']) > 0, readdirSync(anonymous)], [503, true, []])
  } finally {
    for (const request of open.splice(0)) request.destroy()
  }
  await new Promise(resolve => setTimeout(resolve, 100))
  assert.equal((await sendPart(device(id(504)), 4, recording, recording.length, 0)).statusCode, 200)
})

test('an upload is finished, and ended, by its row: one begun anew under its id is neither kept for the old nor ended with it; a part with bytes begins none', async (t) => {
  const { store, signIn, uploads } = await server(t)
  signIn('owner@example.org')
  const recording = wav(1)
  const upload = { id: id(1), userId: 1, device: null, bodyBytes: recording.length, keptBytes: recording.length }
  const item = { id: id(1), kind: 'sound' as const, ...PLACE, takenAt: TAKEN_AT, durationS: 1 }
  const whole = () => {
    assert.equal(store.media.addUploadPart(upload, 0, recording, Date.now()), 0)
    assert.deepEqual(readdirSync(uploads), [])
    assert.equal(store.media.addUploadPart(upload, 0, Buffer.alloc(0), Date.now()), 0)
    const taken = store.media.addUploadPart(upload, 0, recording, Date.now())
    assert.ok(typeof taken === 'object' && 'serial' in taken)
    return taken.serial
  }
  const first = whole()
  store.media.endUpload(first)
  const second = whole()
  assert.notEqual(second, first)
  store.media.endUpload(first)
  assert.equal(store.media.uploadStands(upload, Date.now()), recording.length)
  assert.equal(store.media.addMedia(1, item, '{}', recording, first), 'ended')
  assert.equal(store.media.uploadStands(upload, Date.now()), recording.length)
  assert.equal(typeof store.media.addMedia(1, item, '{}', recording, second), 'object')
  assert.deepEqual(readdirSync(uploads), [])
})

test('a FLAC comes only in parts; one that holds other samples, another rate or more seconds than its upload may is refused before it is rebuilt', async (t) => {
  const { signIn, upload, uploads } = await server(t)
  const owner = signIn('owner@example.org')
  const { flac } = await flacAndWav(noise(20_000, 40))
  let read = false
  const body = new Readable({
    read() {
      read = true
      this.push(flac)
      this.push(null)
    },
  })
  assert.deepEqual([(await upload(owner, 1, body, 'audio/flac')).statusCode, read], [415, false])
  assert.equal((await upload(owner, 1, flac, 'audio/flac; x=1')).statusCode, 415)

  const path = join(uploads, 'rebuilt')
  const slow = (await flacAndWav(noise(20_000, 40), 7_000)).flac
  for (const [what, file, limits] of [
    ['fewer samples said', flac, { samples: 19_999, secondsMax: 600 }], ['more samples said', flac, { samples: 20_001, secondsMax: 600 }],
    ['7 kHz', slow, { samples: 20_000, secondsMax: 600 }], ['a third of a second allowed', flac, { samples: 20_000, secondsMax: 0.3 }],
  ] as const) {
    assert.equal(typeof await wavFileOfFlac(file, path, limits), 'string', what)
    assert.equal(existsSync(path), false, what)
  }
  const kept = await wavFileOfFlac(flac, path, { samples: 20_000, secondsMax: 600 })
  assert.ok(typeof kept === 'object' && kept.bytes === 40_044 && readFileSync(path).length === 40_044)
})

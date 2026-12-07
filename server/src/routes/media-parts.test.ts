// Recordings and photos sent in parts against a real SQLite file and media directory: one kept as one
// sent whole, going on from where it stood after a part was lost or sent twice, its last answer asked
// again; a take that travels as the page's FLAC kept as its WAV to the bit, any other FLAC or one that
// holds more than it said refused and ended; a part refused before its body is read when its sign-in,
// its headers, its upload's room or the day's takes do not let it, or when it would begin an upload
// with bytes; an upload's room held, on the disk for its body and what is kept of it, and its take
// counted from its first part, once, whichever way it then comes; a connection's uploads an hour counted
// by those begun, whole and in parts together; the parts of takes without an account read four at a
// time; one id one upload of one owner and one length; an upload no part of which came for a day
// dropped, an account's deleted with it.
import assert from 'node:assert/strict'
import { existsSync, readFileSync, readdirSync, statfsSync, utimesSync } from 'node:fs'
import { request as httpRequest, type ClientRequest, type IncomingMessage } from 'node:http'
import type { AddressInfo } from 'node:net'
import { tmpdir } from 'node:os'
import { DatabaseSync } from 'node:sqlite'
import { join } from 'node:path'
import { Readable } from 'node:stream'
import test from 'node:test'
import { UPLOAD_PART_BYTES_MAX } from '../../../frontend/src/lib/upload-in-parts.ts'
import { RECORDING_SAMPLES_MAX } from '../../../frontend/src/lib/wav.ts'
import { ANONYMOUS_TAKES_A_DEVICE_A_DAY, MEDIA_ITEMS_MAX, UPLOAD_NOT_CONTINUED_MS } from '../accounts/store.ts'
import { DEVICE, ORIGIN, PHOTO, PLACE, TAKEN_AT, about, flacAndWav, id, noise, pointAndTime, server, wav } from '../test-fixtures/media-routes.ts'

const device = (name = DEVICE) => ({ origin: ORIGIN, 'x-quietmap-device': name })

test('a recording sent in parts is kept as one sent whole, and goes on from where it stood after a part was lost or sent twice', async (t) => {
  const { app, signIn, upload, sendPart, media, uploads } = await server(t)
  const owner = signIn('owner@example.org')
  const recording = wav(2)
  const began = await sendPart(owner, 1, recording, 0, 0)
  assert.deepEqual([began.statusCode, began.headers['upload-offset'], began.payload], [204, '0', ''])
  assert.equal((await sendPart(owner, 1, recording, 0, 10_000)).headers['upload-offset'], '10000')
  // The part after a lost one says where it begins; the server, where the upload stands.
  const ahead = await sendPart(owner, 1, recording, 20_000, 10_000)
  assert.deepEqual([ahead.statusCode, ahead.headers['upload-offset']], [409, '10000'])
  // A part whose answer was lost comes again: answered with where the upload stands, taken once.
  assert.deepEqual([(await sendPart(owner, 1, recording, 0, 10_000)).headers['upload-offset'], readFileSync(join(uploads, id(1))).length], ['10000', 10_000])
  // A page reloaded asks with an empty part from the start.
  const asked = await sendPart(owner, 1, recording, 0, 0)
  assert.deepEqual([asked.statusCode, asked.headers['upload-offset']], [409, '10000'])
  assert.equal((await app.inject({ url: `/api/media?lat=${PLACE.lat}&lng=${PLACE.lng}`, headers: { cookie: owner.cookie } })).json().items.length, 0)
  const kept = await sendPart(owner, 1, recording, 10_000, recording.length)
  assert.equal(kept.statusCode, 200)
  assert.deepEqual(kept.json(), (await upload(owner, 1, recording)).json())
  assert.deepEqual(readFileSync(join(media, '1', `${id(1)}.wav`)), recording)
  assert.deepEqual(readdirSync(uploads), [])
  // Its last answer lost, the page asks again and learns it is kept.
  assert.deepEqual((await sendPart(owner, 1, recording, 0, 0)).json(), kept.json())
  assert.deepEqual((await sendPart(owner, 1, recording, 10_000, recording.length)).json(), kept.json())
})

test("a take travels as the page's FLAC and is kept as its WAV to the bit, with or without an account; a photo in parts as it came", async (t) => {
  const { app, store, signIn, sendInParts, anonymous } = await server(t)
  const owner = signIn('owner@example.org')
  const { flac, wav: recording } = await flacAndWav(noise(48_000 * 3 + 5, 40))
  assert.ok(flac.length < recording.length / 2, `${flac.length} of ${recording.length}`)
  const samples = { 'content-type': 'audio/flac', 'x-quietmap-samples': String((recording.length - 44) / 2) }
  const kept = await sendInParts(owner, 1, flac, 30_000, samples)
  assert.deepEqual([kept.statusCode, kept.json()], [200, { id: id(1), kind: 'sound', ...PLACE, takenAt: TAKEN_AT, bytes: recording.length, durationS: (recording.length - 44) / 2 / 48_000 }])
  const read = await app.inject({ url: `/api/media/${id(1)}`, headers: { cookie: owner.cookie } })
  assert.deepEqual([read.headers['content-type'], read.rawPayload.equals(recording)], ['audio/wav', true])
  assert.equal((await sendInParts(device(), 2, flac, 30_000, samples)).statusCode, 200)
  assert.deepEqual(readFileSync(join(anonymous, `${id(2)}.wav`)), recording)
  assert.deepEqual(store.claimAnonymousTakes(1, DEVICE), { claimed: 1, left: 0 })

  // A motion photo's clip after the image, the whole in three parts.
  const taken = Buffer.concat([PHOTO, Buffer.from('a motion photo clip')])
  const photo = await sendInParts(owner, 3, taken, 300, { 'content-type': 'image/jpeg' })
  assert.deepEqual([photo.statusCode, photo.json().kind], [200, 'photo'])
  assert.deepEqual((await app.inject({ url: `/api/media/${id(3)}`, headers: { cookie: owner.cookie } })).rawPayload, taken)
})

test("a FLAC that is not the page's, holds more than it said or lasts too long without an account is refused, and its upload ended", async (t) => {
  const { signIn, sendInParts, sendPart, uploads } = await server(t)
  const owner = signIn('owner@example.org')
  const { flac } = await flacAndWav(noise(20_000, 40))
  const type = { 'content-type': 'audio/flac' }
  const flipped = Buffer.from(flac)
  flipped[flac.length - 5] ^= 1
  for (const [what, body, samples] of [['a flipped bit', flipped, 20_000], ['fewer samples said', flac, 19_999], ['a WAV named FLAC', wav(1), 8_000]] as const) {
    const refused = await sendInParts(owner, 1, body, 30_000, { ...type, 'x-quietmap-samples': String(samples) })
    assert.equal(refused.statusCode, 400, what)
    assert.deepEqual(readdirSync(uploads), [], what)
  }
  // A FLAC says its samples, and is no longer than they are verbatim: its WAV's room covers its body.
  for (const samples of [undefined, String(RECORDING_SAMPLES_MAX + 1), '1', '4000']) {
    assert.equal((await sendPart(owner, 1, flac, 0, 0, { ...type, ...(samples ? { 'x-quietmap-samples': samples } : {}) })).statusCode, 400, samples)
  }
  // Eleven minutes of silence: 2 kB of FLAC.
  const long = await flacAndWav(new Int16Array(8_000 * 660), 8_000)
  assert.equal((await sendInParts(owner, 2, long.flac, 30_000, { ...type, 'x-quietmap-samples': String(8_000 * 660) })).statusCode, 200)
  const refused = await sendInParts(device(), 3, long.flac, 30_000, { ...type, 'x-quietmap-samples': String(8_000 * 660) })
  assert.deepEqual([refused.statusCode, refused.json().error], [400, 'A take is at most 10 minutes'])
  assert.deepEqual(readdirSync(uploads), [])
})

test('a part is refused before its body is read when its sign-in, its headers or its place in the upload are wrong', async (t) => {
  const { app, signIn, sendPart, uploads } = await server(t)
  const owner = signIn('owner@example.org')
  const recording = wav(1)
  /** The answer to a part whose body must stay unread. */
  const unread = async (headers: Record<string, string>, fields: Record<string, string>, offset = 0, k = 1) => {
    let read = false
    const body = new Readable({
      read() {
        read = true
        this.push(recording.subarray(offset, offset + 1_000))
        this.push(null)
      },
    })
    const answer = await sendPart(headers, k, recording, offset, 1_000, fields, body)
    return read ? 'read' : answer.statusCode
  }
  assert.equal((await sendPart(owner, 1, recording, 0, 0)).statusCode, 204)
  for (const [status, headers, fields] of [
    [401, { origin: ORIGIN }, {}], [403, { ...owner, origin: 'https://evil.test' }, {}], [409, { ...owner, 'x-quietmap-account': 'other@example.org' }, {}],
    [415, owner, { 'content-type': 'audio/mpeg' }], [415, device(), { 'content-type': 'image/jpeg' }], [400, owner, { 'upload-offset': 'x' }],
    [400, owner, { 'upload-length': '0' }], [400, owner, { 'upload-length': '500' }], [413, owner, { 'upload-length': String(200 * 1024 ** 2) }],
    [400, owner, { 'x-quietmap-media': about({ lat: 91 }) }], [400, device(), { 'x-quietmap-media': about() }], [400, device('short'), {}],
    [400, owner, { 'upload-length': String(recording.length + 1) }], [415, owner, { 'content-encoding': 'gzip' }],
  ] as const) {
    assert.equal(await unread(headers, fields), status, `${status} ${JSON.stringify(fields)}`)
  }
  // A part that begins past where the upload stands, or one with bytes for an upload not begun, is
  // answered with where it stands, and nothing of it kept or begun.
  assert.equal(await unread(owner, {}, 5_000), 409)
  assert.equal(await unread(owner, {}, 5_000, 7), 409)
  assert.equal(await unread(owner, {}, 0, 7), 409)
  assert.equal(await unread(device(), {}, 0, 7), 409)
  assert.deepEqual(readdirSync(uploads).map(name => [name, readFileSync(join(uploads, name)).length]), [[id(1), 0]])
  // The empty part may come without its length, as a request without a body does.
  assert.equal((await app.inject({ method: 'PATCH', url: `/api/media/${id(8)}`, headers: { ...owner, 'content-type': 'audio/wav', 'x-quietmap-media': about(), 'upload-offset': '0', 'upload-length': '100' } })).statusCode, 204)
  // A part's bytes are at most what the server reads at once.
  const large = Buffer.alloc(UPLOAD_PART_BYTES_MAX + 1_000)
  assert.equal((await sendPart(owner, 2, large, 0, 0)).statusCode, 204)
  assert.equal((await sendPart(owner, 2, large, 0, UPLOAD_PART_BYTES_MAX + 1)).statusCode, 413)
})

test("an upload in parts holds its room from its first part: an account's items, the disk's floor, a device's takes of the day, each counted once", async (t) => {
  const { store, database, signIn, upload, sendPart, sendInParts, sendAnonymous } = await server(t)
  const owner = signIn('owner@example.org')
  const recording = wav(0.01)
  for (let k = 0; k < MEDIA_ITEMS_MAX - 1; k++) assert.equal(typeof store.addMedia(1, { id: id(1_000 + k), kind: 'sound', ...PLACE, takenAt: TAKEN_AT, durationS: 0.01 }, '{}', recording), 'object')
  assert.equal((await sendPart(owner, 1, recording, 0, 0)).statusCode, 204)
  const full = await sendPart(owner, 2, recording, 0, 0)
  assert.deepEqual([full.statusCode, full.json().error], [507, 'An account keeps at most 200 recordings and photos, 2 GiB'])
  assert.equal((await upload(owner, 2, recording)).statusCode, 507)
  // The upload that holds the last room is kept in it, in parts or whole.
  assert.equal((await upload(owner, 1, recording)).statusCode, 200)
  assert.equal((await sendPart(owner, 3, recording, 0, 0)).statusCode, 507)

  const receipts = () => ({ ...new DatabaseSync(database, { readOnly: true }).prepare('SELECT count(*) AS count, sum(bytes) AS bytes FROM anonymous_receipts').get() })
  for (let k = 0; k < ANONYMOUS_TAKES_A_DEVICE_A_DAY - 1; k++) assert.equal((await sendInParts(device(), 100 + k, recording, 100)).statusCode, 200)
  // The day's last take is counted when it begins, and kept though the day is then spent.
  assert.equal((await sendPart(device(), 200, recording, 0, 0)).statusCode, 204)
  assert.deepEqual(receipts(), { count: ANONYMOUS_TAKES_A_DEVICE_A_DAY, bytes: ANONYMOUS_TAKES_A_DEVICE_A_DAY * recording.length })
  const refused = await sendPart(device(), 201, recording, 0, 0)
  assert.equal(refused.statusCode, 429)
  assert.ok(Number(refused.headers['retry-after']) > 86_000)
  assert.equal((await sendAnonymous(201, recording)).statusCode, 429)
  // Refused for its body and sent again under its id, it takes no second place in the device's day.
  assert.equal((await sendPart(device(), 200, Buffer.alloc(recording.length), 0, recording.length)).statusCode, 400)
  assert.equal((await sendPart(device(), 200, recording, 0, 0)).statusCode, 204)
  // A page from before the parts sends it whole: not refused for the place its own beginning holds, nor
  // when it sends it again after a lost answer.
  for (const _answer of ['kept', 'lost and sent again']) assert.equal((await sendAnonymous(200, recording)).statusCode, 200, _answer)
  assert.deepEqual(receipts(), { count: ANONYMOUS_TAKES_A_DEVICE_A_DAY, bytes: ANONYMOUS_TAKES_A_DEVICE_A_DAY * recording.length })
  // Begun in parts and then sent whole by a page from before them: one take, counted once.
  assert.equal((await sendPart(device(id(7)), 300, recording, 0, 0)).statusCode, 204)
  assert.equal((await sendAnonymous(300, recording, { device: id(7) })).statusCode, 200)
  assert.deepEqual(receipts(), { count: ANONYMOUS_TAKES_A_DEVICE_A_DAY + 1, bytes: (ANONYMOUS_TAKES_A_DEVICE_A_DAY + 1) * recording.length })

  // The disk has room for the body and what is kept of it at once, or the upload does not begin: here
  // a floor a WAV and a half under what is free.
  const long = wav(400, 0.25, 48_000)
  const disk = statfsSync(tmpdir())
  const low = await server(t, { diskFreeMinBytes: disk.bavail * disk.bsize - 1.5 * long.length })
  assert.equal((await low.sendPart(low.signIn('owner@example.org'), 1, long, 0, 0)).statusCode, 507)
  assert.equal((await low.sendPart(device(), 2, long, 0, 0)).statusCode, 507)
  assert.equal((await low.sendPart(device(), 3, recording, 0, 0)).statusCode, 204)
  // What is free is first the uploads' begun, whose bytes come by and by: a floor three WAVs under it
  // has room for one upload's body and WAV, not for a second's too.
  const held = await server(t, { diskFreeMinBytes: disk.bavail * disk.bsize - 3 * long.length })
  assert.equal((await held.sendPart(device(), 1, long, 0, 0)).statusCode, 204)
  assert.equal((await held.sendPart(held.signIn('owner@example.org'), 2, long, 0, 0)).statusCode, 507)
  assert.equal((await held.sendAnonymous(3, long, { device: id(9) })).statusCode, 507)
  assert.equal((await held.sendPart(device(), 4, recording, 0, 0)).statusCode, 204)
})

test('the parts of takes without an account are read four at a time across the server; an empty part waits for none', async (t) => {
  const { app, sendPart } = await server(t)
  await app.listen({ port: 0, host: '127.0.0.1' })
  const { port } = app.server.address() as AddressInfo
  const recording = wav(1)
  const open: ClientRequest[] = []
  t.after(() => { for (const request of open) request.destroy() })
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
  for (let k = 0; k < 4; k++) void begin(k)
  await new Promise(resolve => setTimeout(resolve, 100))
  const busy = await begin(4)
  assert.equal(busy.statusCode, 503)
  assert.ok(Number(busy.headers['retry-after']) > 0)
  assert.equal((await sendPart(device(id(504)), 4, recording, 0, 0)).statusCode, 204)
  for (const request of open.splice(0)) request.destroy()
  await new Promise(resolve => setTimeout(resolve, 100))
  assert.equal((await sendPart(device(id(504)), 4, recording, 0, 1_000)).statusCode, 204)
})

test("a connection's uploads of the hour are those it began, whole and in parts together, however many parts each takes", async (t) => {
  const { sendPart, sendInParts, sendAnonymous } = await server(t, { limited: true })
  const recording = wav(0.01)
  for (let k = 0; k < 5; k++) assert.equal((await sendAnonymous(k, recording, { device: id(900 + k) })).statusCode, 200)
  for (let k = 5; k < 9; k++) assert.equal((await sendInParts(device(id(900 + k)), k, recording, 20)).statusCode, 200)
  assert.equal((await sendPart(device(), 9, recording, 0, 0)).statusCode, 204)
  const refused = await sendPart(device(id(910)), 10, recording, 0, 0)
  assert.equal(refused.statusCode, 429)
  assert.match(refused.json().error, /from this connection this hour/)
  assert.equal((await sendAnonymous(11, recording, { device: id(911) })).statusCode, 429)
  // The upload begun within the hour's ten goes on, and is asked about, without counting again.
  for (let offset = 0; offset < recording.length - 20; offset += 20) assert.equal((await sendPart(device(), 9, recording, offset, 20)).statusCode, 204)
  assert.equal((await sendPart(device(), 9, recording, 0, 0)).statusCode, 409)
  assert.equal((await sendPart(device(), 9, recording, recording.length - 4, 4)).statusCode, 200)
})

test('one id is one upload: of the account or the device that began it, of the lengths it began with', async (t) => {
  const { signIn, sendPart, sendAnonymous, upload, uploads } = await server(t)
  const owner = signIn('owner@example.org')
  const recording = wav(1)
  for (const [headers, k] of [[owner, 1], [device(), 2]] as const) {
    for (const bytes of [0, 1_000]) assert.equal((await sendPart(headers, k, recording, 0, bytes)).statusCode, 204)
  }
  for (const [headers, k] of [[signIn('other@example.org'), 1], [device(), 1], [owner, 2], [device(id(5)), 2]] as const) {
    const other = await sendPart(headers, k, recording, 1_000, 1_000)
    assert.deepEqual([other.statusCode, other.headers['upload-offset']], [409, undefined])
  }
  assert.equal((await upload(signIn('other@example.org'), 1, recording)).statusCode, 409)
  assert.equal((await sendAnonymous(2, recording, { device: id(5) })).statusCode, 409)
  assert.equal((await sendPart(owner, 1, wav(2), 1_000, 1_000)).statusCode, 400)
  assert.deepEqual(readdirSync(uploads).map(name => readFileSync(join(uploads, name)).length), [1_000, 1_000])
})

test('an upload no part of which came for a day is dropped with what came of it; deleting the account deletes its parts at once', async (t) => {
  const { app, store, signIn, sendPart, uploads } = await server(t)
  const owner = signIn('owner@example.org')
  const recording = wav(1)
  for (const [headers, k] of [[owner, 1], [owner, 2], [device(), 3]] as const) {
    for (const bytes of [0, 1_000]) assert.equal((await sendPart(headers, k, recording, 0, bytes)).statusCode, 204)
  }
  const now = Date.now()
  const before = (now - UPLOAD_NOT_CONTINUED_MS - 1_000) / 1_000
  for (const k of [1, 3]) utimesSync(join(uploads, id(k)), before, before)
  store.forgetEnded(now)
  assert.deepEqual(readdirSync(uploads), [id(2)])
  // It begins again, its room free.
  const again = await sendPart(owner, 1, recording, 1_000, 1_000)
  assert.deepEqual([again.statusCode, again.headers['upload-offset']], [409, '0'])
  assert.equal((await app.inject({ method: 'DELETE', url: '/api/me', headers: owner })).statusCode, 204)
  assert.equal(existsSync(join(uploads, id(2))), false)
  assert.deepEqual(readdirSync(uploads), [])
})

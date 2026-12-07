// A body sent to the map in parts: an empty part first, which a refusal answers before any byte went;
// then parts from where the server says the upload stands, after a reload too; a lost part ending the
// sending with what the server holds, a part taken whose answer was lost among it at the next; a part as
// large as the line carried in eight seconds, from the smallest and at most four times the part before; a part never answered, or whose answer
// never ends, given up; a server that says the upload stands where it cannot not asked for ever. And an
// upload as the page sends it: tried again by itself when the server has no such address, and told when
// the browser can no longer read it.
import assert from 'node:assert/strict'
import test from 'node:test'

import { uploadMedia } from '../src/lib/media.ts'
import { UPLOAD_PART_BYTES_MAX, sendInParts } from '../src/lib/upload-in-parts.ts'

const BODY = new Blob([Uint8Array.from({ length: 700_000 }, (_, k) => k % 251)])
const KEPT = { id: 'a'.repeat(32) }

/** The map's server in place of `fetch`: it takes parts as the routes do, from `stands` bytes of the
 *  body, carrying `bytesASecond` on the test's clock, and answers the `k`th request as `answers[k]` says
 *  instead ('lost': no answer; 'taken': the part taken and no answer; 'never': none until given up;
 *  'headers': an answer whose body never ends; 'ended': the upload gone, at its start again; a number:
 *  that status; [status, offset]: that answer). */
function mapServer(t, { stands = 0, bytesASecond = Infinity, answers = {} } = {}) {
  const parts = []
  let clock = 0
  t.mock.method(performance, 'now', () => clock)
  t.mock.method(globalThis, 'fetch', async (url, { method, headers, body, signal }) => {
    const part = { offset: Number(headers['Upload-Offset']), length: Number(headers['Upload-Length']), bytes: Buffer.from(await body.arrayBuffer()) }
    assert.deepEqual([url, method, headers['X-Test'], part.length], ['/api/media/x', 'PATCH', 'kept', BODY.size])
    const answer = answers[parts.length]
    parts.push(part)
    clock += part.bytes.length / bytesASecond * 1000
    if (answer === 'lost') throw new TypeError('Failed to fetch')
    if (answer === 'never') return new Promise((_resolve, reject) => signal.addEventListener('abort', () => reject(new DOMException('', 'AbortError'))))
    if (answer === 'headers') return new Response(new ReadableStream({ start: stream => signal.addEventListener('abort', () => stream.error(new DOMException('', 'AbortError'))) }))
    if (typeof answer === 'number') return Response.json({ error: 'refused' }, { status: answer })
    if (answer === 'ended') stands = 0
    const [status, offset] = answer === 'ended' ? [409, 0] : Array.isArray(answer) ? answer : []
    if (status) return new Response(null, { status, headers: { 'Upload-Offset': String(offset) } })
    if (part.offset !== stands) return Response.json({}, { status: 409, headers: { 'Upload-Offset': String(stands) } })
    stands += part.bytes.length
    if (answer === 'taken') throw new TypeError('Failed to fetch')
    return stands === BODY.size ? Response.json(KEPT) : new Response(null, { status: 204, headers: { 'Upload-Offset': String(stands) } })
  })
  return parts
}
const send = () => sendInParts('/api/media/x', { 'X-Test': 'kept' }, BODY, new AbortController().signal)
const whole = async parts => Buffer.concat(parts.map(part => part.bytes)).equals(Buffer.from(await BODY.arrayBuffer()))

test('a body goes as an empty part, then parts from where the upload stands, until the answer that keeps it', async t => {
  const parts = mapServer(t)
  const { response, stands } = await send()
  assert.deepEqual([await response.json(), stands], [KEPT, 344_064])
  assert.deepEqual(parts.map(part => [part.offset, part.bytes.length]), [[0, 0], [0, 16_384], [16_384, 65_536], [81_920, 262_144], [344_064, 355_936]])
  assert.ok(await whole(parts))
})

test('a refusal answers the empty part: no byte of the body went', async t => {
  const parts = mapServer(t, { answers: { 0: 507 } })
  const { response, stands } = await send()
  assert.deepEqual([response.status, stands, parts.map(part => part.bytes.length)], [507, 0, [0]])
})

test('after a reload it goes on from where the server stands, and sends nothing twice', async t => {
  const parts = mapServer(t, { stands: 300_000 })
  assert.deepEqual(await (await send()).response.json(), KEPT)
  assert.deepEqual(parts.map(part => [part.offset, part.bytes.length]), [[0, 0], [300_000, 16_384], [316_384, 65_536], [381_920, 262_144], [644_064, 55_936]])
})

test('a lost part ends the sending and tells what the server holds; the next goes on after the last taken', async t => {
  const parts = mapServer(t, { bytesASecond: 12_500, answers: { 0: 'lost', 4: 'lost' } })
  // Sent: nothing; then 16 kB, 66 kB and 100 kB lost; then the rest.
  assert.deepEqual(await send(), { response: null, stands: 0 })
  assert.deepEqual(await send(), { response: null, stands: 81_920 })
  assert.deepEqual(await (await send()).response.json(), KEPT)
  // Sent twice: the lost part alone, 100 kB of 700.
  assert.equal(parts.reduce((bytes, part) => bytes + part.bytes.length, 0), 800_000)
  assert.ok(await whole(parts.filter((_, k) => k !== 4)))
})

test('a part is what the line carried in eight seconds the part before, between 16 KiB and 4 MiB, at most four times the part before', async t => {
  const sizes = async bytesASecond => {
    const parts = mapServer(t, { bytesASecond })
    await send()
    t.mock.restoreAll()
    return parts.slice(1, 5).map(part => part.bytes.length)
  }
  assert.deepEqual(await sizes(12_500), [16_384, 65_536, 100_000, 100_000])
  assert.deepEqual(await sizes(1_000), [16_384, 16_384, 16_384, 16_384])
  assert.deepEqual(await sizes(10_000_000), [16_384, 65_536, 262_144, 355_936])
  assert.ok(UPLOAD_PART_BYTES_MAX < 10_000_000 * 8)
})

for (const stalled of ['never', 'headers']) test(`a part ${stalled === 'never' ? 'never answered' : 'whose answer never ends'} is given up after two minutes`, async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] })
  mapServer(t, { answers: { 1: stalled } })
  const sending = send()
  for (let k = 0; k < 10; k++) await new Promise(resolve => setImmediate(resolve))
  t.mock.timers.tick(119_000)
  const early = await Promise.race([sending, new Promise(resolve => setImmediate(() => resolve('waiting')))])
  assert.equal(early, 'waiting')
  t.mock.timers.tick(1_000)
  assert.deepEqual(await sending, { response: null, stands: 0 })
})

test('a part taken whose answer was lost is among what the server holds at the next sending', async t => {
  mapServer(t, { answers: { 1: 'taken' } })
  assert.deepEqual(await send(), { response: null, stands: 0 })
  t.mock.restoreAll()
  mapServer(t, { stands: 16_384, answers: { 1: 'lost' } })
  assert.deepEqual(await send(), { response: null, stands: 16_384 })
})

test('a server that says the upload stands where it cannot is not asked for ever', async t => {
  for (const [what, answers, requests, stands] of [
    ['a part taken, and the upload not at its end', { 1: [204, 5] }, 2], ['a part taken, and the upload where it was', { 1: [204, 0] }, 2],
    ['past the body', { 1: [409, 700_001] }, 2], ['nowhere', { 1: [409, 'x'] }, 2], ['elsewhere twice running', { 1: [409, 5], 2: [409, 5] }, 3],
    ['at its end, and nothing kept', { 1: [204, 700_000] }, 2, 700_000],
  ]) {
    const parts = mapServer(t, { answers, stands })
    assert.equal((await send()).response, null, what)
    assert.equal(parts.length, requests, what)
    t.mock.restoreAll()
  }
  // An upload that ended meanwhile stands at its start, and begins again with an empty part.
  const parts = mapServer(t, { answers: { 2: 'ended' } })
  assert.deepEqual(await (await send()).response.json(), KEPT)
  assert.deepEqual(parts.slice(2, 6).map(part => [part.offset, part.bytes.length]), [[16_384, 65_536], [0, 0], [0, 16_384], [16_384, 65_536]])
})

test('an upload goes again by itself when the server has no such address, and is told when the browser can no longer read it', async t => {
  const upload = { id: 'a'.repeat(32), kind: 'photo', account: 'owner@example.org', lat: 50, lng: 14, takenAt: 1, durationS: null, body: BODY, details: {} }
  t.mock.method(globalThis, 'fetch', async () => Response.json({ error: 'Not Found' }, { status: 404 }))
  assert.deepEqual(await uploadMedia(upload, new AbortController().signal), { problem: 'The map cannot take it now.', refused: false, stands: 0 })
  const lost = { type: 'image/jpeg', size: 9, slice: () => ({ arrayBuffer: () => Promise.reject(new DOMException('', 'NotFoundError')) }) }
  assert.deepEqual(await uploadMedia({ ...upload, body: lost }, new AbortController().signal), { problem: 'This browser can no longer read it.', refused: true, stands: 0 })
})

test('a sending aborted ends', async t => {
  mapServer(t, { answers: { 1: 'never' } })
  const aborted = new AbortController()
  const sending = sendInParts('/api/media/x', { 'X-Test': 'kept' }, BODY, aborted.signal)
  for (let k = 0; k < 10; k++) await new Promise(resolve => setImmediate(resolve))
  aborted.abort()
  assert.deepEqual(await sending, { response: null, stands: 0 })
})

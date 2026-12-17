// The media routes on a fresh SQLite file and media directory for their tests, with a signed-in
// visitor's and a page without an account's requests, whole and in parts.
import assert from 'node:assert/strict'
import { readFileSync, readdirSync, statSync } from 'node:fs'
import { mkdtemp, rm } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import type { Readable } from 'node:stream'
import type test from 'node:test'
import Fastify, { type FastifyInstance } from 'fastify'
import compress from '@fastify/compress'
import rateLimit from '@fastify/rate-limit'
import { flacEncoder } from '../../../frontend/src/lib/flac.ts'
import { pcm16, wavHeader } from '../../../frontend/src/lib/wav.ts'
import { AccountStore } from '../accounts/store.ts'
import { accountRoutes } from '../routes/account.ts'
import { mediaRoutes } from '../routes/media.ts'

export const ORIGIN = 'https://map.test'
export const PLACE = { lat: 51.5074, lng: -0.1278 }
export const TAKEN_AT = Date.parse('2026-10-25T18:00:00Z')

export const wav = (seconds: number, level = 0.25, rate = 8_000) => {
  const pcm = pcm16(new Float32Array(seconds * rate).fill(level))
  return Buffer.concat([Buffer.from(wavHeader(pcm.byteLength, rate)), Buffer.from(pcm.buffer)])
}
/** `samples` at `rate` as the page's FLAC, added in blocks of `block`, and as the WAV the map keeps of them. */
export async function flacAndWav(samples: Int16Array<ArrayBuffer>, rate = 48_000, block = 4_800): Promise<{ flac: Buffer, wav: Buffer }> {
  const encoder = flacEncoder(rate)
  for (let from = 0; from < samples.length; from += block) encoder.add(samples.subarray(from, from + block))
  return { flac: Buffer.from(await encoder.end().arrayBuffer()), wav: Buffer.concat([Buffer.from(wavHeader(samples.byteLength, rate)), Buffer.from(samples.buffer)]) }
}
/** Noise within ±`amplitude`, the same at each call. */
export function noise(samples: number, amplitude: number): Int16Array<ArrayBuffer> {
  let seed = 1
  return Int16Array.from({ length: samples }, () => {
    seed = (seed * 1_103_515_245 + 12_345) & 0x7fff_ffff
    return Math.round((seed / 0x7fff_ffff * 2 - 1) * amplitude)
  })
}
export const PHOTO = readFileSync(new URL('../media/photo-with-gps.jpg', import.meta.url))
export const id = (k: number) => k.toString(16).padStart(32, '0')
export const about = (fields: object = {}) =>
  encodeURIComponent(JSON.stringify({ ...PLACE, takenAt: TAKEN_AT, details: { microphone: 'Jiří’s iPhone Microphone' }, ...fields }))
export const pointAndTime = (fields: object = {}) => encodeURIComponent(JSON.stringify({ ...PLACE, takenAt: TAKEN_AT, ...fields }))
export const DEVICE = 'd'.repeat(32)

/** The free bytes of a test's own disk before it writes: the disk the tests share changes meanwhile. */
export const DISK_FREE_BYTES = 1024 ** 4

/** A disk of the test's own for the store's free bytes: `DISK_FREE_BYTES` less what the test wrote under
 *  `directory`, so that a file written before its room is judged still counts. */
export function freeBytesOfTestDisk(directory: string): () => number {
  return () => DISK_FREE_BYTES - readdirSync(directory, { recursive: true, withFileTypes: true })
    .filter(entry => entry.isFile())
    .reduce((bytes, entry) => bytes + statSync(join(entry.parentPath, entry.name)).size, 0)
}

/** The requests `app` admits to their bodies' reading, past every check of their headers: the function
 *  returned runs `begin` and waits until `count` more are admitted, failing after ten seconds rather
 *  than waiting for ever. A request left open keeps the server's close, and so the test, waiting: the
 *  caller ends its requests in a `finally`. */
export function admissionsOf(app: FastifyInstance): (count: number, begin: () => void) => Promise<void> {
  let admitted = 0
  app.addHook('preParsing', async (_request, _reply, payload) => {
    admitted++
    return payload
  })
  return async (count, begin) => {
    const until = admitted + count
    const deadline = Date.now() + 10_000
    begin()
    while (admitted < until) {
      assert.ok(Date.now() < deadline, `${count} requests admitted to their bodies' reading within ten seconds`)
      await new Promise(resolve => setTimeout(resolve, 10))
    }
  }
}

/** The routes on a fresh database, the disk deemed to have room unless `diskFreeMinBytes` says (against
 *  the test's own disk), each client's requests limited as the map's when `limited`. */
export async function server(t: test.TestContext, { diskFreeMinBytes = 0, limited = false, anonymousKeptBytesMax = undefined as number | undefined } = {}) {
  const directory = await mkdtemp(join(tmpdir(), 'qm-media-'))
  const database = join(directory, 'accounts.sqlite')
  const store = new AccountStore(database, { diskFreeMinBytes, anonymousKeptBytesMax, freeBytesOf: freeBytesOfTestDisk(directory) })
  const app = Fastify()
  await app.register(compress)
  if (limited) await app.register(rateLimit, { global: false })
  const accounts = { store, origin: ORIGIN, sendLink: async () => {} }
  await app.register(accountRoutes, { accounts })
  await app.register(mediaRoutes, { accounts })
  t.after(async () => {
    await app.close()
    store.close()
    await rm(directory, { recursive: true, force: true })
  })
  /** A signed-in visitor's headers for `email`: the session's cookie and the account the page names. */
  const signIn = (email: string) => {
    const session = store.useLink(store.requestLink(email, Date.now())!.token, Date.now())
    return { origin: ORIGIN, cookie: `__Host-qm_session=${session}`, 'x-quietmap-account': email }
  }
  const upload = (headers: Record<string, string>, k: number, body: Buffer | Readable, type = 'audio/wav', header = about()) =>
    app.inject({ method: 'PUT', url: `/api/media/${id(k)}`, payload: body, headers: { ...headers, 'content-type': type, 'x-quietmap-media': header } })
  /** A take sent without an account from the map's page on `device`. */
  const sendAnonymous = (k: number, body: Buffer, { type = 'audio/wav', device = DEVICE, origin = ORIGIN, header = pointAndTime() } = {}) =>
    app.inject({ method: 'PUT', url: `/api/media/anonymous/${id(k)}`, payload: body,
      headers: { origin, 'content-type': type, 'x-quietmap-device': device, 'x-quietmap-media': header } })
  /** The part of `body` from `offset`, `bytes` long, of the upload under id `k`, as the page sends it: by
   *  an account's `headers`, or without an account by a device's; its bytes read from `payload`. */
  const sendPart = (headers: Record<string, string>, k: number, body: Buffer, offset: number, bytes: number, fields: Record<string, string> = {},
    payload: Buffer | Readable = body.subarray(offset, offset + bytes)) => {
    const anonymous = 'x-quietmap-device' in headers
    return app.inject({ method: 'PATCH', url: `/api/media/${anonymous ? 'anonymous/' : ''}${id(k)}`, payload, headers: {
      'content-type': 'audio/wav', 'x-quietmap-media': anonymous ? pointAndTime() : about(), 'upload-offset': String(offset), 'upload-length': String(body.length),
      'content-length': String(Math.min(bytes, body.length - offset)), ...headers, ...fields,
    } })
  }
  /** `body` sent as the page sends it: an empty part that begins it, then parts of `bytes`; the last answer. */
  const sendInParts = async (headers: Record<string, string>, k: number, body: Buffer, bytes: number, fields: Record<string, string> = {}) => {
    let answer = await sendPart(headers, k, body, 0, 0, fields)
    for (let offset = 0; answer.statusCode === 204 && offset < body.length; offset += bytes) answer = await sendPart(headers, k, body, offset, bytes, fields)
    return answer
  }
  const claim = (headers: Record<string, string>, device = DEVICE) =>
    app.inject({ method: 'POST', url: '/api/media/claim', headers: { ...headers, 'x-quietmap-device': device } })
  return { app, store, database, signIn, upload, sendAnonymous, sendPart, sendInParts, claim, media: `${database}-media`, anonymous: `${database}-anonymous`, uploads: `${database}-uploads` }
}

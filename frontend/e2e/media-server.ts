// The map's server for the recording specs, answered in the page: an account, signed in or not, whose
// server takes the recordings and photos sent to it in parts as the map's does (a part that begins where
// the upload stands taken, any other answered with where it stands, the whole kept once every byte is
// in) and plays them back as the WAV it keeps, or has no such address while `takesParts(false)`, as a
// server from before the parts; the takes sent without an account, as `answerAnonymous`
// answers each sending's first part; and the claims of an account signed in on the phone, as
// `answerClaim` answers them; `holdMe` keeps the session's answer until its release. A sending is one go
// of the page at an upload, which begins with an empty part.
import type { Page, Request, Route } from '@playwright/test'
import { FLAC_MIME, flacStream } from '../src/lib/flac'
import { wavOfFlac } from '../../server/src/media/flac'
import { POINT, installHermeticMap } from './support'

export const ACCOUNT = 'owner@example.org'
export const json = (route: Route, body: unknown, status = 200) =>
  route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })

/** A sending: what its parts' headers said, and the upload's whole body if this sending completed it. */
export interface Sent { id: string, type: string, account: string, about: { lat: number, lng: number, takenAt: number, details: Record<string, unknown> }, body: Buffer }
export interface SentWithoutAccount { id: string, type: string, device: string, about: Record<string, unknown>, body: Buffer }
/** A part as it came: the upload's id, where it begins and its bytes. */
export interface Part { id: string, offset: number, bytes: number }

/** The WAV the map keeps of a take's body, the page's FLAC. */
export function wavOf(body: Buffer): Buffer {
  const wav = wavOfFlac(body)
  if (typeof wav === 'string') throw new Error(wav)
  return wav
}

/** A map signed in, or after `signIn()` when not `signedIn`, whose server keeps what is sent, refusing
 *  the first upload when `refuseFirst`, and reached by an upload only after `reach()` when not
 *  `reachable`. */
export async function signedInMap(page: Page, { refuseFirst = false, reachable = true, signedIn = true } = {}) {
  await installHermeticMap(page, POINT)
  let meHeld: Promise<void> | null = null
  await page.route('**/api/me', async route => {
    await meHeld
    return signedIn ? json(route, { email: ACCOUNT, titles: [], recent: [] }) : json(route, { error: 'Not signed in' }, 401)
  })
  const kept: object[] = []
  const sent: Sent[] = []
  const anonymous: SentWithoutAccount[] = []
  const parts: Part[] = []
  /** The bytes of each upload so far, by its id. */
  const uploads = new Map<string, Buffer>()
  let losePart: (part: Part) => boolean = () => false
  let loseAnswer: (part: Part) => boolean = () => false
  let partsTaken = true
  /** Takes a part as the map does; `whole` once every byte is in, else the answer is sent. A part
   *  `losePart` picks gets no answer, as on a line that dropped, and nothing of it is kept; one
   *  `loseAnswer` picks is taken, and its answer lost. */
  const takePart = async (route: Route, request: Request): Promise<Buffer | null> => {
    const headers = request.headers()
    const id = new URL(request.url()).pathname.split('/').pop()!
    const bytes = request.postDataBuffer() ?? Buffer.alloc(0)
    const part = { id, offset: Number(headers['upload-offset']), bytes: bytes.length }
    parts.push(part)
    if (losePart(part)) return void await route.abort('connectionfailed'), null
    if (!partsTaken) return void await json(route, { error: 'Not Found' }, 404), null
    const stands = uploads.get(id) ?? Buffer.alloc(0)
    if (part.offset !== stands.length) return void await route.fulfill({ status: 409, headers: { 'Upload-Offset': String(stands.length) } }), null
    const now = Buffer.concat([stands, bytes])
    uploads.set(id, now)
    if (loseAnswer(part)) return void await route.abort('connectionfailed'), null
    if (now.length === Number(headers['upload-length'])) return now
    return void await route.fulfill({ status: 204, headers: { 'Upload-Offset': String(now.length) } }), null
  }
  const begins = (request: Request) => request.headers()['upload-offset'] === '0' && !request.postDataBuffer()?.length
  await page.route('**/api/media?**', route => json(route, { items: kept }))
  await page.route(/\/api\/media\/[0-9a-f]{32}$/, async route => {
    const request = route.request()
    const id = new URL(request.url()).pathname.split('/').pop()!
    if (request.method() === 'GET') {
      const stored = sent.find(each => each.id === id && each.body.length)
      if (!stored) return route.fulfill({ status: 404 })
      return stored.type === FLAC_MIME ? route.fulfill({ status: 200, contentType: 'audio/wav', body: wavOf(stored.body) })
        : route.fulfill({ status: 200, contentType: stored.type, body: stored.body })
    }
    if (request.method() !== 'PATCH') return route.fulfill({ status: 404 })
    const headers = request.headers()
    const about = JSON.parse(decodeURIComponent(headers['x-quietmap-media']))
    if (begins(request)) sent.push({ id, type: headers['content-type'], account: headers['x-quietmap-account'], about, body: Buffer.alloc(0) })
    if (!reachable) return route.abort('connectionfailed')
    if (refuseFirst && sent.length === 1) return json(route, { error: 'The map has no room for it now. Try again later.' }, 507)
    const body = await takePart(route, request)
    if (!body) return
    sent.filter(each => each.id === id).at(-1)!.body = body
    const stream = headers['content-type'] === FLAC_MIME ? flacStream(body)! : null
    const item = {
      id, kind: headers['content-type'] === 'image/jpeg' ? 'photo' : 'sound', lat: about.lat, lng: about.lng, takenAt: about.takenAt, bytes: stream ? 44 + stream.samples * 2 : body.length,
      durationS: stream ? stream.samples / stream.sampleRate : null,
    }
    kept.push(item)
    return json(route, item)
  })
  let answerAnonymous = async (route: Route, take: SentWithoutAccount) => {
    const body = await takePart(route, route.request())
    if (!body) return
    take.body = body
    return json(route, { id: take.id, kind: 'sound', ...take.about, bytes: body.length, durationS: 1 })
  }
  await page.route(/\/api\/media\/anonymous\/[0-9a-f]{32}$/, route => {
    const request = route.request()
    const headers = request.headers()
    const id = new URL(request.url()).pathname.split('/').pop()!
    if (begins(request)) {
      anonymous.push({ id, type: headers['content-type'], device: headers['x-quietmap-device'], about: JSON.parse(decodeURIComponent(headers['x-quietmap-media'])), body: Buffer.alloc(0) })
    }
    return answerAnonymous(route, anonymous.filter(each => each.id === id).at(-1)!)
  })
  const claims: string[] = []
  let answerClaim = (route: Route) => json(route, { claimed: anonymous.length, left: 0 })
  await page.route('**/api/media/claim', route => {
    claims.push(route.request().headers()['x-quietmap-device'])
    return answerClaim(route)
  })
  return {
    sent, anonymous, parts, claims, reach: () => { reachable = true }, signIn: () => { signedIn = true },
    /** The parts `lose` picks get no answer from then on. */
    loseParts: (lose: typeof losePart) => { losePart = lose },
    /** The parts `lose` picks are taken from then on, and their answers lost. */
    loseAnswers: (lose: typeof loseAnswer) => { loseAnswer = lose },
    takesParts: (taken: boolean) => { partsTaken = taken },
    answerAnonymous: (answer: (route: Route, take: SentWithoutAccount) => unknown) => { answerAnonymous = async (route, take) => void await answer(route, take) },
    answerClaim: (answer: typeof answerClaim) => { answerClaim = answer },
    /** Holds the session's answer until the returned release. */
    holdMe() {
      let release!: () => void
      meHeld = new Promise(resolve => { release = resolve })
      return () => { meHeld = null; release() }
    },
  }
}

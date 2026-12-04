// The map's server for the recording specs, answered in the page: an account, signed in or not, whose
// server keeps the recordings and photos sent to it and plays them back, the takes sent without an
// account, as `answerAnonymous` answers them, and the claims of an account signed in on the phone, as
// `answerClaim` answers them; `holdMe` keeps the session's answer until its release.
import type { Page, Route } from '@playwright/test'
import { POINT, installHermeticMap } from './support'

export const ACCOUNT = 'owner@example.org'
export const json = (route: Route, body: unknown, status = 200) =>
  route.fulfill({ status, contentType: 'application/json', body: JSON.stringify(body) })

export interface Sent { id: string, type: string, account: string, about: { lat: number, lng: number, takenAt: number, details: Record<string, unknown> }, body: Buffer }
export interface SentWithoutAccount { id: string, type: string, device: string, about: Record<string, unknown>, body: Buffer }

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
  await page.route('**/api/media?**', route => json(route, { items: kept }))
  await page.route(/\/api\/media\/[0-9a-f]{32}$/, route => {
    const request = route.request()
    const id = new URL(request.url()).pathname.split('/').pop()!
    if (request.method() === 'GET') {
      const stored = sent.find(each => each.id === id)
      return stored ? route.fulfill({ status: 200, contentType: stored.type, body: stored.body }) : route.fulfill({ status: 404 })
    }
    if (request.method() !== 'PUT') return route.fulfill({ status: 404 })
    const headers = request.headers()
    const about = JSON.parse(decodeURIComponent(headers['x-quietmap-media']))
    const body = request.postDataBuffer()!
    sent.push({ id, type: headers['content-type'], account: headers['x-quietmap-account'], about, body })
    if (!reachable) return route.abort('connectionfailed')
    if (refuseFirst && sent.length === 1) return json(route, { error: 'The map has no room for it now. Try again later.' }, 507)
    const sound = headers['content-type'] === 'audio/wav'
    const item = {
      id, kind: sound ? 'sound' : 'photo', lat: about.lat, lng: about.lng, takenAt: about.takenAt, bytes: body.length,
      durationS: sound ? body.readUInt32LE(40) / 2 / body.readUInt32LE(24) : null,
    }
    kept.push(item)
    return json(route, item)
  })
  const anonymous: SentWithoutAccount[] = []
  let answerAnonymous = (route: Route, take: SentWithoutAccount) => json(route, { id: take.id, kind: 'sound', ...take.about, bytes: take.body.length, durationS: 1 })
  await page.route(/\/api\/media\/anonymous\/[0-9a-f]{32}$/, route => {
    const request = route.request()
    const headers = request.headers()
    const take = { id: new URL(request.url()).pathname.split('/').pop()!, type: headers['content-type'], device: headers['x-quietmap-device'],
      about: JSON.parse(decodeURIComponent(headers['x-quietmap-media'])), body: request.postDataBuffer()! }
    anonymous.push(take)
    return answerAnonymous(route, take)
  })
  const claims: string[] = []
  let answerClaim = (route: Route) => json(route, { claimed: anonymous.length, left: 0 })
  await page.route('**/api/media/claim', route => {
    claims.push(route.request().headers()['x-quietmap-device'])
    return answerClaim(route)
  })
  return {
    sent, anonymous, claims, reach: () => { reachable = true }, signIn: () => { signedIn = true },
    answerAnonymous: (answer: typeof answerAnonymous) => { answerAnonymous = answer },
    answerClaim: (answer: typeof answerClaim) => { answerClaim = answer },
    /** Holds the session's answer until the returned release. */
    holdMe() {
      let release!: () => void
      meHeld = new Promise(resolve => { release = resolve })
      return () => { meHeld = null; release() }
    },
  }
}

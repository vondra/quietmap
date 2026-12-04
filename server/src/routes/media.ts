// A signed-in visitor's recordings and photos of places (../accounts/store.ts keeps them,
// ../media/check.ts reads what an upload is): uploaded under an id the page chose, so that a retry
// after a lost answer keeps one copy; listed within 30 m of a point; read and deleted by their
// account alone. An upload is refused before its body is read when the sign-in's checks fail
// (./account.ts), and checked again once it is in, as the account may have been deleted meanwhile.
// A take recorded without an account, given with its pressing of record, comes from the map's own
// pages as the page's WAV alone, at most ten minutes, with its point and time and nothing written,
// under a device's random id, every header checked before its body is read; it is limited per client,
// per device and per day, with when it reopens, kept with no owner, shown to nobody, and owned by an
// account signed in on that device once the page claims it, as a claim's own checks pass before any
// body is read.
import send from '@fastify/send'
import type { FastifyInstance, FastifyReply, FastifyRequest } from 'fastify'
import { RECORDING_SAMPLES_MAX, RECORDING_SECONDS_MAX } from '../../../frontend/src/lib/wav.ts'
import { point } from '../accounts/places.ts'
import { HOUR_MS } from '../accounts/store.ts'
import { MEDIA_KINDS, photoOf, soundOf, type MediaKind } from '../media/check.ts'
import { checked, signedIn, type Accounts } from './account.ts'

/** An item's id: 128 random bits in hex. */
const ID = /^[0-9a-f]{32}$/
/** An upload's point, time and details: URI-encoded JSON, as a header carries Latin-1 only. */
const ABOUT_HEADER = 'x-quietmap-media'
const DETAILS_MAX = 4096
/** A photo, which the page draws at most 2048 pixels a side (frontend/src/lib/photo.ts), takes about
 *  1 MB and at most 3 (a square of noise); the room above takes those pages drew at 4096 pixels before. */
const PHOTO_BYTES_MAX = 16 * 1024 ** 2
const UPLOADS_A_CLIENT_AN_HOUR = { config: { rateLimit: { max: 60, timeWindow: HOUR_MS } } }
const ANONYMOUS_TAKES_A_CLIENT_AN_HOUR = { config: { rateLimit: { max: 10, timeWindow: HOUR_MS, errorResponseBuilder: () => ({
  statusCode: 429, error: 'Too many recordings without an account from this connection this hour. Sign in to send more, or try again in an hour.',
}) } } }
const CLAIMS_A_CLIENT_AN_HOUR = { config: { rateLimit: { max: 30, timeWindow: HOUR_MS } } }
/** The browser's random id its takes without an account carry (frontend/src/lib/media.ts). */
const DEVICE_HEADER = 'x-quietmap-device'
const DAY_MS = 86_400_000

/** An upload's point, time and details as its header sends them, or what is wrong with them; a take
 *  without an account carries its point and time alone. */
function parseAbout(header: unknown, now: number, signedOut = false): { at: { lat: number, lng: number }, takenAt: number, details: string } | string {
  let sent: unknown
  try {
    sent = JSON.parse(decodeURIComponent(String(header ?? '')))
  } catch {
    return `${ABOUT_HEADER} must be URI-encoded JSON`
  }
  const about = (typeof sent === 'object' && sent !== null ? sent : {}) as Record<string, unknown>
  const at = point(about)
  if (!at) return 'lat must be within ±90 and lng a number'
  const { takenAt } = about
  if (!Number.isInteger(takenAt) || (takenAt as number) < 0 || (takenAt as number) > now + DAY_MS) return 'takenAt must be a time (ms)'
  if (signedOut) {
    return Object.keys(about).every(key => key === 'lat' || key === 'lng' || key === 'takenAt')
      ? { at, takenAt: takenAt as number, details: '{}' } : 'A take without an account carries its point and time alone'
  }
  const details = JSON.stringify(about.details)
  if (typeof about.details !== 'object' || about.details === null || details.length > DETAILS_MAX) {
    return `details must be an object of at most ${DETAILS_MAX} characters`
  }
  return { at, takenAt: takenAt as number, details }
}

export async function mediaRoutes(app: FastifyInstance, { accounts }: { accounts: Accounts | null }) {
  // An upload's body as it came, with the kind its type names; no other type (JSON, text) is read.
  app.removeAllContentTypeParsers()
  app.addContentTypeParser('audio/wav', { parseAs: 'buffer', bodyLimit: 44 + RECORDING_SAMPLES_MAX * 2 },
    (_request, body, done) => done(null, { kind: 'sound', body }))
  app.addContentTypeParser('image/jpeg', { parseAs: 'buffer', bodyLimit: PHOTO_BYTES_MAX },
    (_request, body, done) => done(null, { kind: 'photo', body }))

  app.put<{ Params: { id: string } }>('/api/media/:id', {
    ...UPLOADS_A_CLIENT_AN_HOUR,
    onRequest: async (request, reply) => {
      if (!signedIn(accounts, request, reply, { change: true })) return reply
    },
  }, async (request, reply) => {
    const ready = signedIn(accounts, request, reply, { change: true })
    if (!ready) return
    const [{ store }, user] = ready
    const about = parseAbout(request.headers[ABOUT_HEADER], Date.now())
    if (typeof about === 'string') return reply.status(400).send({ error: about })
    if (!ID.test(request.params.id)) return reply.status(400).send({ error: 'The id must be 32 hex digits' })
    const { kind, body } = request.body as { kind: MediaKind, body: Buffer }
    const sound = kind === 'sound' ? soundOf(body) : null
    const file = kind === 'photo' ? photoOf(body) : body
    if (typeof sound === 'string' || typeof file === 'string') return reply.status(400).send({ error: sound ?? file })
    const item = store.addMedia(user.id, {
      id: request.params.id, kind, ...about.at, takenAt: about.takenAt, durationS: sound?.durationS ?? null,
    }, about.details, file as Buffer)
    if (item === 'taken') return reply.status(409).send({ error: 'Another recording or photo has this id' })
    if (item === 'full') return reply.status(507).send({ error: 'An account keeps at most 200 recordings and photos, 2 GiB' })
    if (item === 'disk full') return reply.status(507).send({ error: 'The map has no room for it now. Try again later.' })
    return item
  })

  /** The device's random id a request names, else null with the answer sent. */
  const deviceOf = (request: FastifyRequest, reply: FastifyReply) => {
    const device = request.headers[DEVICE_HEADER]
    if (typeof device === 'string' && ID.test(device)) return device
    return void reply.status(400).send({ error: `${DEVICE_HEADER} must be 32 hex digits` }), null
  }
  /** A take without an account's headers, all checked before its body is read: its device, point and
   *  time, else null with the answer sent. */
  const anonymousHeaders = (request: FastifyRequest<{ Params: { id: string } }>, reply: FastifyReply) => {
    if (!checked(accounts, request, reply, { change: true })) return null
    if (request.headers['content-type'] !== MEDIA_KINDS.sound.mime) return void reply.status(415).send({ error: 'A take without an account is a recording' }), null
    if (!ID.test(request.params.id)) return void reply.status(400).send({ error: 'The id must be 32 hex digits' }), null
    const device = deviceOf(request, reply)
    if (!device) return null
    const about = parseAbout(request.headers[ABOUT_HEADER], Date.now(), true)
    if (typeof about === 'string') return void reply.status(400).send({ error: about }), null
    return { device, about }
  }

  app.put<{ Params: { id: string } }>('/api/media/anonymous/:id', {
    ...ANONYMOUS_TAKES_A_CLIENT_AN_HOUR,
    onRequest: async (request, reply) => {
      if (!anonymousHeaders(request, reply)) return reply
    },
  }, async (request, reply) => {
    const headers = anonymousHeaders(request, reply)
    if (!headers) return
    const { body } = request.body as { body: Buffer }
    const sound = soundOf(body)
    if (typeof sound === 'string') return reply.status(400).send({ error: sound })
    if (sound.durationS > RECORDING_SECONDS_MAX) return reply.status(400).send({ error: `A take is at most ${RECORDING_SECONDS_MAX / 60} minutes` })
    const now = Date.now()
    const take = accounts!.store.addAnonymousTake(headers.device, { id: request.params.id, ...headers.about.at, takenAt: headers.about.takenAt, durationS: sound.durationS }, body, now)
    if (take === 'taken') return reply.status(409).send({ error: 'Another recording has this id' })
    if (take === 'kept full') return reply.status(507).send({ error: 'The map keeps no more recordings without an account now. Sign in to send yours.' })
    if (take === 'disk full') return reply.status(507).send({ error: 'The map has no room for it now. Try again later.' })
    if ('limit' in take) {
      reply.header('Retry-After', String(Math.max(1, Math.ceil((take.reopensAt - now) / 1000))))
      return reply.status(429).send({ error: take.limit === 'device'
        ? 'This phone sent its recordings without an account for today. Sign in to send more, or try tomorrow.'
        : 'The map takes no more recordings without an account today. Sign in to send yours, or try tomorrow.' })
    }
    return take
  })

  app.post('/api/media/claim', {
    ...CLAIMS_A_CLIENT_AN_HOUR,
    onRequest: async (request, reply) => {
      if (!signedIn(accounts, request, reply, { change: true })) return reply
      if (request.headers['content-length'] !== undefined && request.headers['content-length'] !== '0' || request.headers['transfer-encoding']) {
        return reply.status(400).send({ error: 'A claim has no body' })
      }
      if (!deviceOf(request, reply)) return reply
    },
  }, async (request, reply) => {
    const ready = signedIn(accounts, request, reply, { change: true })
    if (!ready) return
    const [{ store }, user] = ready
    return store.claimAnonymousTakes(user.id, deviceOf(request, reply)!)
  })

  app.get<{ Querystring: { lat?: string, lng?: string } }>('/api/media', async (request, reply) => {
    const ready = signedIn(accounts, request, reply, {})
    if (!ready) return
    const [{ store }, user] = ready
    const at = point({ lat: Number(request.query.lat), lng: Number(request.query.lng) })
    if (!at) return reply.status(400).send({ error: 'lat must be within ±90 and lng a number' })
    return { items: store.mediaNear(user.id, at) }
  })

  // Read by an <audio> or <img>, which send the cookie alone; a player asks for ranges (iOS's for
  // bytes 0-1 first), so the bytes go uncompressed.
  app.get<{ Params: { id: string } }>('/api/media/:id', { compress: false }, async (request, reply) => {
    const ready = signedIn(accounts, request, reply, {})
    if (!ready) return
    const [{ store }, user] = ready
    const file = ID.test(request.params.id) ? store.mediaFile(user.id, request.params.id) : null
    if (!file) return reply.status(404).send({ error: 'No such recording or photo' })
    const sent = await send(request.raw, `/${file.name}`, { root: file.directory, cacheControl: false, etag: false, lastModified: false })
    if (sent.type !== 'file') {
      // An error's own headers describe its HTML page; a range past the end keeps its Content-Range.
      if (sent.statusCode === 416) return reply.status(416).header('Content-Range', sent.headers['Content-Range']).send({ error: 'No such range' })
      return reply.status(sent.statusCode).send({ error: 'The file could not be read' })
    }
    return reply.status(sent.statusCode).headers(sent.headers).header('Content-Type', MEDIA_KINDS[file.kind].mime)
      .header('X-Content-Type-Options', 'nosniff').header('Content-Disposition', `inline; filename="${file.name}"`).send(sent.stream)
  })

  app.delete<{ Params: { id: string } }>('/api/media/:id', async (request, reply) => {
    const ready = signedIn(accounts, request, reply, { change: true })
    if (!ready) return
    const [{ store }, user] = ready
    return ID.test(request.params.id) && store.deleteMedia(user.id, request.params.id)
      ? reply.status(204).send()
      : reply.status(404).send({ error: 'No such recording or photo' })
  })
}

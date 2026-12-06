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
// body is read. Either comes whole in one PUT, a WAV or a JPEG, as a page from before the parts sends
// it, or in parts (frontend/src/lib/upload-in-parts.ts): each part a PATCH that says where it begins in
// the body and how long the body is, with every header the whole upload carries, judged once, before
// the part's body is read. The first part, empty, begins the upload, so that no byte is read before it
// is admitted: its room is held, and a take without an account counted, from then, and only a part that
// begins one counts against a client's uploads an hour. A part that begins where the upload stands is
// taken and answered with where it stands now; any other is answered with that, unread. Once every byte
// is in, the body is read outside the database's lock, checked, and kept if its upload still stands. A
// take's FLAC says its samples in a header, by which the room of the WAV rebuilt from it
// (../media/flac.ts) is held, and is refused if it holds others.
import { readFile } from 'node:fs/promises'
import send from '@fastify/send'
import type { FastifyInstance, FastifyReply, FastifyRequest } from 'fastify'
import { FLAC_MIME, flacBytesMax } from '../../../frontend/src/lib/flac.ts'
import { UPLOAD_PART_BYTES_MAX } from '../../../frontend/src/lib/upload-in-parts.ts'
import { RECORDING_SAMPLES_MAX, RECORDING_SECONDS_MAX } from '../../../frontend/src/lib/wav.ts'
import { point } from '../accounts/places.ts'
import { HOUR_MS, type AnonymousRefusal, type KeptFile, type UploadInParts, type UploadStands } from '../accounts/store.ts'
import { MEDIA_KINDS, keptOf, soundOf, type MediaKind } from '../media/check.ts'
import { wavFileOfFlac } from '../media/flac.ts'
import { checked, signedIn, type Accounts } from './account.ts'

/** An item's id: 128 random bits in hex. */
const ID = /^[0-9a-f]{32}$/
/** An upload's point, time and details: URI-encoded JSON, as a header carries Latin-1 only. */
const ABOUT_HEADER = 'x-quietmap-media'
const DETAILS_MAX = 4096
/** A photo, which the page draws at most 2048 pixels a side (frontend/src/lib/photo.ts), takes about
 *  1 MB and at most 3 (a square of noise); the room above takes those pages drew at 4096 pixels before. */
const PHOTO_BYTES_MAX = 16 * 1024 ** 2
const WAV_HEADER_BYTES = 44
/** An upload's most bytes by its type; no other type is read. */
const BODY_BYTES_MAX: Record<string, number> = {
  [MEDIA_KINDS.sound.mime]: WAV_HEADER_BYTES + RECORDING_SAMPLES_MAX * 2,
  [FLAC_MIME]: flacBytesMax(RECORDING_SAMPLES_MAX),
  [MEDIA_KINDS.photo.mime]: PHOTO_BYTES_MAX,
}
const UPLOADS_A_CLIENT_AN_HOUR = 60
const ANONYMOUS_TAKES_A_CLIENT_AN_HOUR = 10
/** The samples a FLAC says it holds, by which room is held for its WAV. */
const SAMPLES_HEADER = 'x-quietmap-samples'
const ACCOUNT_FULL = 'An account keeps at most 200 recordings and photos, 2 GiB'
/** A second finishing of an upload that is being finished comes again after this. */
const FINISHING_RETRY_S = 1
const CLAIMS_A_CLIENT_AN_HOUR = { config: { rateLimit: { max: 30, timeWindow: HOUR_MS } } }
/** Takes without an account, whole or their parts, read at once across the server, each up to its
 *  body's most in memory. */
const ANONYMOUS_IN_FLIGHT_MAX = 4
const ANONYMOUS_BUSY_RETRY_S = 10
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
  // An upload's body as it came; no other type (JSON, text) is read.
  app.removeAllContentTypeParsers()
  for (const [type, bodyLimit] of Object.entries(BODY_BYTES_MAX)) {
    app.addContentTypeParser(type, { parseAs: 'buffer', bodyLimit }, (_request, body, done) => done(null, { type, body }))
  }
  /** What a part's headers said, parsed and judged once, before its body is read: its upload, its point
   *  and time, and whether it goes on with an upload begun, which counts against no limit. */
  const parts = new WeakMap<FastifyRequest, { part: Part, about: Exclude<ReturnType<typeof parseAbout>, string>, continues: boolean }>()
  /** A client's uploads an hour, begun whole or in parts, counted together once their own checks passed;
   *  nothing where the server limits no route (a test's). */
  const anHour = (max: number, error?: string) => app.hasDecorator('rateLimit') ? app.rateLimit({
    max, timeWindow: HOUR_MS, allowList: request => parts.get(request)?.continues ?? false, ...(error ? { errorResponseBuilder: () => ({ statusCode: 429, error }) } : {}),
  }) : async () => {}
  const uploadsAnHour = anHour(UPLOADS_A_CLIENT_AN_HOUR)
  const anonymousTakesAnHour = anHour(ANONYMOUS_TAKES_A_CLIENT_AN_HOUR,
    'Too many recordings without an account from this connection this hour. Sign in to send more, or try again in an hour.')

  /** A refusal sent, with when a limit reopens; null when there is none. A take refused without an
   *  account stays one after a sign-in: it is told to wait, and only new ones to go by the account. */
  const refused = (reply: FastifyReply, refusal: AnonymousRefusal | 'taken' | 'ended' | 'full' | 'other lengths' | null, now: number) => {
    if (refusal === null) return null
    if (refusal === 'taken') return reply.status(409).send({ error: 'Another recording or photo has this id' })
    if (refusal === 'ended') return reply.status(409).header('Upload-Offset', '0').send({ error: 'The upload ended meanwhile' })
    if (refusal === 'other lengths') return reply.status(400).send({ error: 'The upload began with other lengths' })
    if (refusal === 'full') return reply.status(507).send({ error: ACCOUNT_FULL })
    if (refusal === 'kept full') return reply.status(507).send({ error: 'The map keeps no more recordings without an account now. Sign in to send new ones; this one waits.' })
    if (refusal === 'disk full') return reply.status(507).send({ error: 'The map has no room for it now. Try again later.' })
    reply.header('Retry-After', String(Math.max(1, Math.ceil((refusal.reopensAt - now) / 1000))))
    return reply.status(429).send({ error: refusal.limit === 'device'
      ? 'This phone sent its recordings without an account for today. Sign in to send more, or try tomorrow.'
      : 'The map takes no more recordings without an account today. Sign in to send new ones; this one goes tomorrow.' })
  }

  /** What a part says of its upload, of `owner`, read from its headers: its type, where it begins, the
   *  body's bytes and the bytes kept of it; else null with the answer sent. */
  const partOf = (request: FastifyRequest<{ Params: { id: string } }>, reply: FastifyReply, owner: Pick<UploadInParts, 'userId' | 'device'>) => {
    const type = request.headers['content-type'] ?? ''
    // A body coded on its way would be read to another length than its headers were judged by.
    if (!(type in BODY_BYTES_MAX) || (owner.device !== null && type === MEDIA_KINDS.photo.mime) || request.headers['content-encoding'] !== undefined) {
      return void reply.status(415).send({ error: owner.device === null ? 'An upload is a recording or a photo' : 'A take without an account is a recording' }), null
    }
    if (!ID.test(request.params.id)) return void reply.status(400).send({ error: 'The id must be 32 hex digits' }), null
    const [offset, bodyBytes, said, samples] = ['upload-offset', 'upload-length', 'content-length', SAMPLES_HEADER]
      .map(name => /^\d{1,9}$/.test(String(request.headers[name])) ? Number(request.headers[name]) : NaN)
    // The empty part may come without a length, as any request without a body.
    const partBytes = request.headers['content-length'] === undefined && request.headers['transfer-encoding'] === undefined ? 0 : said
    if (!(bodyBytes >= 1 && offset + partBytes <= bodyBytes)) {
      return void reply.status(400).send({ error: 'A part says where it begins, its length and its upload\'s, within which it lies' }), null
    }
    if (bodyBytes > BODY_BYTES_MAX[type]) return void reply.status(413).send({ error: 'Too large to keep' }), null
    // A FLAC is no longer than its samples verbatim, so the room held for its WAV covers its body too.
    if (type === FLAC_MIME && !(samples >= 1 && samples <= RECORDING_SAMPLES_MAX && bodyBytes <= flacBytesMax(samples))) {
      return void reply.status(400).send({ error: `${SAMPLES_HEADER} must be the FLAC's samples, at most ${RECORDING_SAMPLES_MAX}, and its bytes no more than theirs` }), null
    }
    return { id: request.params.id, ...owner, bodyBytes, keptBytes: type === FLAC_MIME ? WAV_HEADER_BYTES + samples * 2 : bodyBytes, type, offset, partBytes }
  }
  type Part = NonNullable<ReturnType<typeof partOf>>
  /** Where an upload stands, sent: kept already, its bytes so far, or its refusal. */
  const sendStands = (reply: FastifyReply, stands: Exclude<UploadStands, null>, now: number) => {
    if (typeof stands === 'number') return reply.status(409).header('Upload-Offset', String(stands)).send({ error: 'The upload stands elsewhere' })
    return typeof stands === 'object' && 'id' in stands ? reply.send(stands) : refused(reply, stands, now)
  }
  /** Before a part's body is read: whether the part, with its point and time as `about` read them, may
   *  come, as it begins an upload free to begin, which has its room, with no bytes, so that none are read
   *  before the upload is admitted, or goes on where the upload stands; else the answer is sent. */
  const partComes = (request: FastifyRequest, reply: FastifyReply, part: Part, about: ReturnType<typeof parseAbout>) => {
    if (typeof about === 'string') return void reply.status(400).send({ error: about }), false
    const now = Date.now()
    const stands = accounts!.store.uploadStands(part, now)
    if (stands === null ? part.offset + part.partBytes > 0 : stands !== part.offset) return void sendStands(reply, stands ?? 0, now), false
    parts.set(request, { part, about, continues: stands !== null })
    return true
  }
  // The uploads being finished, by their rows: one finishing of an upload at a time.
  const finishing = new Set<number>()
  /** Takes the body of a part that came: where the upload stands after it, or, with every byte in, the
   *  item kept of the whole body, read and checked outside the database's lock, a FLAC rebuilt to its
   *  WAV's file a few frames at a time; a body refused ends the upload. */
  const takePart = async (request: FastifyRequest, reply: FastifyReply) => {
    const { store } = accounts!
    const { part, about } = parts.get(request)!
    const body = (request.body as { body: Buffer } | undefined)?.body ?? Buffer.alloc(0)
    const taken = store.addUploadPart(part, part.offset, body, Date.now())
    if (taken === part.offset + body.length) return reply.status(204).header('Upload-Offset', String(taken)).send()
    if (typeof taken !== 'object' || !('serial' in taken)) return sendStands(reply, taken, Date.now())
    if (finishing.has(taken.serial)) {
      return reply.status(503).header('Retry-After', String(FINISHING_RETRY_S)).send({ error: 'The map is keeping it now.' })
    }
    finishing.add(taken.serial)
    try {
      const whole = await readFile(taken.body)
      const secondsMax = part.device === null ? Infinity : RECORDING_SECONDS_MAX
      let kept: { kind: MediaKind, file: KeptFile, durationS: number | null } | string
      if (part.type === FLAC_MIME) {
        const wav = await wavFileOfFlac(whole, taken.rebuilt, { samples: (part.keptBytes - WAV_HEADER_BYTES) / 2, secondsMax })
        kept = typeof wav === 'string' ? wav : { kind: 'sound', file: { path: taken.rebuilt, ...wav }, durationS: wav.durationS }
      } else {
        const read = keptOf(part.type, whole)
        kept = typeof read === 'string' ? read : read.file.length > part.keptBytes ? 'the upload holds more than it said'
          : (read.durationS ?? 0) > secondsMax ? `A take is at most ${secondsMax / 60} minutes` : read
      }
      if (typeof kept === 'string') {
        store.endUpload(taken.serial)
        return reply.status(400).send({ error: kept })
      }
      const item = { id: part.id, ...about.at, takenAt: about.takenAt }
      const now = Date.now()
      const answer = part.device === null
        ? store.addMedia(part.userId!, { ...item, kind: kept.kind, durationS: kept.durationS }, about.details, kept.file, taken.serial)
        : store.addAnonymousTake(part.device, { ...item, durationS: kept.durationS! }, kept.file, now, taken.serial)
      return typeof answer === 'object' && 'id' in answer ? answer : refused(reply, answer, now)
    } finally {
      finishing.delete(taken.serial)
    }
  }

  /** The type of a whole upload: a FLAC comes only in parts, where its samples say the room it takes. */
  const wholeUploadIsFlac = (request: FastifyRequest) => (request.headers['content-type'] ?? '').split(';')[0].trim().toLowerCase() === FLAC_MIME

  app.put<{ Params: { id: string } }>('/api/media/:id', {
    onRequest: [async (request, reply) => {
      if (!signedIn(accounts, request, reply, { change: true })) return reply
      if (wholeUploadIsFlac(request)) return reply.status(415).send({ error: 'A recording sent whole is a WAV' })
    }, uploadsAnHour],
  }, async (request, reply) => {
    const ready = signedIn(accounts, request, reply, { change: true })
    if (!ready) return
    const [{ store }, user] = ready
    const about = parseAbout(request.headers[ABOUT_HEADER], Date.now())
    if (typeof about === 'string') return reply.status(400).send({ error: about })
    if (!ID.test(request.params.id)) return reply.status(400).send({ error: 'The id must be 32 hex digits' })
    const sent = request.body as { type: string, body: Buffer }
    const kept = keptOf(sent.type, sent.body)
    if (typeof kept === 'string') return reply.status(400).send({ error: kept })
    const item = store.addMedia(user.id, {
      id: request.params.id, kind: kept.kind, ...about.at, takenAt: about.takenAt, durationS: kept.durationS,
    }, about.details, kept.file)
    return typeof item === 'object' ? item : refused(reply, item, Date.now())
  })

  app.patch<{ Params: { id: string } }>('/api/media/:id', {
    bodyLimit: UPLOAD_PART_BYTES_MAX,
    onRequest: [async (request, reply) => {
      const ready = signedIn(accounts, request, reply, { change: true })
      const part = ready && partOf(request, reply, { userId: ready[1].id, device: null })
      if (!part || !partComes(request, reply, part, parseAbout(request.headers[ABOUT_HEADER], Date.now()))) return reply
    }, uploadsAnHour],
  }, async (request, reply) => {
    // Signed in still: the account may have been deleted while the part came.
    return signedIn(accounts, request, reply, { change: true }) ? takePart(request, reply) : reply
  })

  /** The device's random id a request names, else null with the answer sent. */
  const deviceOf = (request: FastifyRequest, reply: FastifyReply) => {
    const device = request.headers[DEVICE_HEADER]
    if (typeof device === 'string' && ID.test(device)) return device
    return void reply.status(400).send({ error: `${DEVICE_HEADER} must be 32 hex digits` }), null
  }
  /** A take without an account's headers, all checked before its body is read: its device, point, time
   *  and length, else null with the answer sent. */
  const anonymousHeaders = (request: FastifyRequest<{ Params: { id: string } }>, reply: FastifyReply) => {
    if (!checked(accounts, request, reply, { change: true })) return null
    if (request.headers['content-type'] !== MEDIA_KINDS.sound.mime || request.headers['content-encoding'] !== undefined) {
      return void reply.status(415).send({ error: 'A take without an account is a recording' }), null
    }
    if (!ID.test(request.params.id)) return void reply.status(400).send({ error: 'The id must be 32 hex digits' }), null
    const device = deviceOf(request, reply)
    if (!device) return null
    const about = parseAbout(request.headers[ABOUT_HEADER], Date.now(), true)
    if (typeof about === 'string') return void reply.status(400).send({ error: about }), null
    const bytes = Number(request.headers['content-length'])
    if (!Number.isInteger(bytes) || bytes <= 0) return void reply.status(411).send({ error: 'A take without an account says its length' }), null
    return { device, about, bytes }
  }
  // The takes without an account being read now: a body is read only once one is admitted, within the
  // day's limits, the bytes kept and the disk, as its length says.
  let anonymousInFlight = 0
  const admitted = new WeakSet<FastifyRequest>()
  const leave = async (request: FastifyRequest) => {
    if (admitted.delete(request)) anonymousInFlight--
  }

  /** A place among the bodies being read for `request`, or the answer sent that the map is busy. */
  const mayBeRead = (request: FastifyRequest, reply: FastifyReply) => {
    if (anonymousInFlight >= ANONYMOUS_IN_FLIGHT_MAX) {
      reply.header('Retry-After', String(ANONYMOUS_BUSY_RETRY_S))
      return void reply.status(503).send({ error: 'The map is taking other recordings now. Yours goes again in a moment.' }), false
    }
    anonymousInFlight++
    admitted.add(request)
    return true
  }

  app.put<{ Params: { id: string } }>('/api/media/anonymous/:id', {
    onRequest: [async (request, reply) => {
      const headers = anonymousHeaders(request, reply)
      if (!headers) return reply
      const now = Date.now()
      if (refused(reply, accounts!.store.admitAnonymousTake(headers.device, request.params.id, headers.bytes, now), now)) return reply
      if (!mayBeRead(request, reply)) return reply
    }, anonymousTakesAnHour],
    onResponse: leave,
    onRequestAbort: leave,
  }, async (request, reply) => {
    const headers = anonymousHeaders(request, reply)
    if (!headers) return
    const { body } = request.body as { body: Buffer }
    const sound = soundOf(body)
    if (typeof sound === 'string') return reply.status(400).send({ error: sound })
    if (sound.durationS > RECORDING_SECONDS_MAX) return reply.status(400).send({ error: `A take is at most ${RECORDING_SECONDS_MAX / 60} minutes` })
    const now = Date.now()
    const take = accounts!.store.addAnonymousTake(headers.device, { id: request.params.id, ...headers.about.at, takenAt: headers.about.takenAt, durationS: sound.durationS }, body, now)
    return typeof take === 'object' && 'id' in take ? take : refused(reply, take, now)
  })

  app.patch<{ Params: { id: string } }>('/api/media/anonymous/:id', {
    bodyLimit: UPLOAD_PART_BYTES_MAX,
    onRequest: [async (request, reply) => {
      const device = checked(accounts, request, reply, { change: true }) && deviceOf(request, reply)
      const part = device && partOf(request, reply, { userId: null, device })
      if (!part || !partComes(request, reply, part, parseAbout(request.headers[ABOUT_HEADER], Date.now(), true))) return reply
      // A part with bytes, and one that finishes the upload, whose whole body is then read.
      if ((part.partBytes > 0 || part.offset === part.bodyBytes) && !mayBeRead(request, reply)) return reply
    }, anonymousTakesAnHour],
    onResponse: leave,
    onRequestAbort: leave,
  }, takePart)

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

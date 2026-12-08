// GET /api/popup?lat=&lon=[&year=][&address=1][&source=ID,...[&piece=K]]: one click's answer (at a
// house number's point, `address=1`, also the building beside it) streamed as it is refined, with an
// opened row's sound path, or one of its pieces ray by ray, when asked: one line of JSON per update
// (application/x-ndjson), each line flushed as `qm-popup` writes it. A failed computation ends the
// stream with one line `{"error": "..."}`; the updates before it are incomplete and must not be
// shown as the level.
import { join } from 'node:path'
import { PassThrough, type Transform } from 'node:stream'
import { constants, createGzip } from 'node:zlib'
import type { FastifyInstance } from 'fastify'
import { EXPENSIVE_ROUTE_RATE_LIMIT } from '../rate-limit.ts'
import type { PopupRequest, PopupRunner, SurroundingsArchives } from '../popup-runner.ts'
import {
  ManifestMissingError,
  manifestBaseZoom,
  readValidatedPmtilesManifest,
} from './heatmap-manifest.ts'
import { SURROUNDINGS_MAX_ZOOM, SURROUNDINGS_MIN_ZOOM } from './heatmap-shared.ts'
import { coordinate, MAX_LATITUDE, wrappedLongitude } from '../../../frontend/src/lib/coordinates.ts'

/** An opened row's parts: one to 32 group ids of 16 hex digits. */
const SOURCE = /^[0-9a-f]{16}(,[0-9a-f]{16}){0,31}$/
/** A listed piece's rank: the popup lists 24. */
const PIECE = /^([0-9]|1[0-9]|2[0-3])$/

/** The click's point and year, or what is wrong with the query. Longitude wraps to -180..180. */
export function parsePopupQuery(
  query: { lat?: unknown; lon?: unknown; year?: unknown; address?: unknown; source?: unknown; piece?: unknown },
  years: readonly string[],
): PopupRequest | string {
  const lat = coordinate(query.lat)
  if (lat === null || Math.abs(lat) > MAX_LATITUDE) return `lat must be a number within ±${MAX_LATITUDE}`
  const lon = coordinate(query.lon)
  if (lon === null) return 'lon must be a number'
  const year = query.year ?? years[0]
  if (typeof year !== 'string' || !years.includes(year)) return `year must be one of ${years.join(', ')}`
  if (query.address !== undefined && query.address !== '1') return 'address must be 1'
  if (query.source !== undefined && (typeof query.source !== 'string' || !SOURCE.test(query.source))) {
    return 'source must be one to 32 ids of 16 hex digits'
  }
  if (query.piece !== undefined && (query.source === undefined || typeof query.piece !== 'string' || !PIECE.test(query.piece))) {
    return 'piece must be 0 to 23, with a source'
  }
  return {
    year,
    lat,
    lon: wrappedLongitude(lon),
    ...(query.address === '1' ? { address: true } : {}),
    ...(typeof query.source === 'string' ? { source: query.source.split(',') } : {}),
    ...(typeof query.piece === 'string' ? { piece: Number(query.piece) } : {}),
  }
}

/** Resolves immutable per-layer heatmap archives from the published manifest when its year matches. */
async function resolveSurroundings(
  tilesDir: string | undefined,
  year: string,
  log: FastifyInstance['log'],
): Promise<SurroundingsArchives | undefined> {
  if (!tilesDir) return undefined
  try {
    const manifest = await readValidatedPmtilesManifest(tilesDir, year)
    if (
      manifest.zoom !== undefined
      && (
        !Number.isInteger(manifest.zoom)
        || (manifest.zoom as number) < SURROUNDINGS_MIN_ZOOM
        || (manifest.zoom as number) > SURROUNDINGS_MAX_ZOOM
      )
    ) {
      log.warn({ zoom: manifest.zoom, year }, 'surroundings manifest zoom out of range')
      return undefined
    }
    const ndenFile = manifest.layers?.total?.file
    if (typeof ndenFile !== 'string') return undefined
    const ldenFile = manifest.layers?.['lden-total']?.file
    return {
      zoom: manifestBaseZoom(manifest),
      nden: join(tilesDir, ndenFile),
      ...(typeof ldenFile === 'string' ? { lden: join(tilesDir, ldenFile) } : {}),
    }
  } catch (error) {
    if (error instanceof ManifestMissingError) return undefined
    const message = error instanceof Error ? error.message : String(error)
    // A manifest published for another year is expected on multi-year trees until each year is painted.
    if (!message.includes(' is for year ')) {
      log.warn({ err: error, year }, 'surroundings manifest unavailable')
    }
    return undefined
  }
}

/** Whether an HTTP `Accept-Encoding` header explicitly accepts `gzip` with a positive q-value. */
export function acceptsGzip(header: string | undefined): boolean {
  if (!header) return false
  for (const item of header.split(',')) {
    const [token, ...params] = item.trim().toLowerCase().split(';')
    if (token.trim() !== 'gzip') continue
    for (const param of params) {
      const match = /^q\s*=\s*(.*)$/.exec(param.trim())
      if (match) {
        const q = Number(match[1])
        return Number.isFinite(q) && q > 0 && q <= 1
      }
    }
    return true
  }
  return false
}

export async function popupRoutes(
  app: FastifyInstance,
  { runner, years, tilesDir }: { runner: PopupRunner; years: readonly string[]; tilesDir?: string },
): Promise<void> {
  app.get<{ Querystring: { lat?: string; lon?: string; year?: string; address?: string; source?: string; piece?: string } }>('/api/popup', {
    // Skip @fastify/compress (it buffers until its window fills): we gzip per line with
    // Z_SYNC_FLUSH when the client accepts gzip so partial updates still flush at once.
    compress: false,
    // A HEAD request would compute a click nobody reads.
    exposeHeadRoute: false,
    config: { rateLimit: EXPENSIVE_ROUTE_RATE_LIMIT },
  }, async (request, reply) => {
    const parsed = parsePopupQuery(request.query, years)
    if (typeof parsed === 'string') return reply.code(400).send({ error: parsed })
    const surroundings = parsed.source ? undefined : await resolveSurroundings(tilesDir, parsed.year, request.log)
    const popupRequest: PopupRequest = surroundings ? { ...parsed, surroundings } : parsed

    const gzip = acceptsGzip(request.headers['accept-encoding'])
    // Z_SYNC_FLUSH on every write emits each NDJSON update immediately rather than filling a zlib window.
    const stream: Transform = gzip ? createGzip({ flush: constants.Z_SYNC_FLUSH }) : new PassThrough()
    const cancel = runner.submit(popupRequest, {
      onLine: (line) => {
        if (!stream.destroyed) stream.write(`${line}\n`)
      },
      onWarning: (stderr) => {
        if (!stream.destroyed) request.log.warn({ click: parsed, stderr }, 'popup warning')
      },
      onEnd: (failure) => {
        // A destroyed stream is a visitor who left: the child was killed for it, nothing failed.
        if (stream.destroyed) return
        if (failure) {
          request.log.warn({ click: parsed, detail: failure.detail }, 'popup failed')
          stream.write(`${JSON.stringify({ error: failure.message })}\n`)
        }
        stream.end()
      },
    })
    if (!cancel) {
      stream.destroy()
      return reply.code(503).header('Retry-After', '1')
        .send({ error: 'The noise service is busy. Try again in a moment.' })
    }
    // The stream closes when it ended or when the client disconnected (Fastify destroys it);
    // cancelling a finished run does nothing.
    stream.on('close', cancel)
    reply
      .type('application/x-ndjson; charset=utf-8')
      // No cache and no proxy may keep or re-encode the stream; nginx-style proxies must not buffer it.
      .header('Cache-Control', 'no-store, no-transform')
      .header('X-Accel-Buffering', 'no')
      .header('Vary', 'Accept-Encoding')
    if (gzip) reply.header('Content-Encoding', 'gzip')
    return reply.send(stream)
  })
}

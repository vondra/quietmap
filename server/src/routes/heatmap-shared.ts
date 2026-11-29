// Shared validation for the heatmap tile routes (heatmap-pmtiles.ts, heatmap-manifest.ts): one
// layer allowlist and one z/x/y bound, so the two can never drift apart.

import type { FastifyReply, FastifyRequest } from 'fastify'

// The world is painted once at WORLD_BASE_ZOOM (512-px tiles); every zoom
// below it is a pyramid level of that same paint, down to z2. Moving the base
// zoom means repainting the whole world — an owner decision, never a
// publication-time parameter.
export const WORLD_BASE_ZOOM = 13
export const MIN_ZOOM = 2
export const MAX_ZOOM = WORLD_BASE_ZOOM
/** Valid heatmap tile zoom range for the 200 m surroundings ring mean (matches `surroundings.rs`). */
export const SURROUNDINGS_MIN_ZOOM = 12
export const SURROUNDINGS_MAX_ZOOM = WORLD_BASE_ZOOM

// Each ID is its own tile tree / pmtiles archive with a distinct HM3
// `source_id` byte in the header. `total` is every layer painted together — the
// default all-layers-on view served as one tile fetch. Every build has the Nden
// archives; the Lden ones (`lden-` before the layer) hold only the squares painted
// with Lden, so a build has all seven or none.
export const NDEN_LAYERS = ['total', 'road', 'railway', 'industrial', 'building', 'ship', 'aircraft'] as const
export const LDEN_LAYERS = NDEN_LAYERS.map(layer => `lden-${layer}`)
export const ALLOWED_LAYERS = new Set<string>([...NDEN_LAYERS, ...LDEN_LAYERS])

/** The manifest naming the published archives, inside the tiles directory. */
export const MANIFEST_FILENAME = 'current.json'

/** A published generation of the archives, as a tile's address names it. */
export const BUILD_ID = /^b\d+$/

/** Every tile route's options. Bodies are already Brotli (served with Content-Encoding: br): opt
 *  out of @fastify/compress so it doesn't re-compress incompressible bytes. CORS on EVERY response
 *  (hits, misses, errors): tiles are public, immutable, cookie-less bytes, `*` is the correct
 *  scope; without Timing-Allow-Origin the browser hides the detailed cross-origin resource timing
 *  (phase breakdown, transferSize; total duration stays visible). */
export const TILE_ROUTE_OPTIONS = {
  compress: false,
  onSend: async (_request: FastifyRequest, reply: FastifyReply, payload: unknown) => {
    reply.header('Access-Control-Allow-Origin', '*')
    reply.header('Timing-Allow-Origin', '*')
    return payload
  },
} as const

/** Sends a tile, or the fact that there is none. Published generations are immutable, so an
 *  archive's miss is cached as hard as its hit. "No tile" is 200 + empty body, NOT 204:
 *  CDNs do not cache 204s by default, so every unpainted tile would round-trip to the origin for
 *  every visitor forever; the decoder maps an empty body to a tile whose every cell is not
 *  assessed, never to silence. The body is a custom binary format (HM3) stored as a whole-file
 *  Brotli stream, declared so the browser decompresses natively; a miss carries no encoding (an
 *  empty stream is not valid Brotli). */
export function sendTile(reply: FastifyReply, stream: Uint8Array | undefined, cacheControl = 'public, max-age=31536000, immutable'): FastifyReply {
  reply.header('Cache-Control', cacheControl)
  if (stream === undefined) return reply.send(Buffer.alloc(0))
  reply.header('Content-Type', 'application/octet-stream')
  reply.header('Content-Encoding', 'br')
  return reply.send(Buffer.from(stream))
}

export interface TileParams {
  layer: string
  z: number
  x: number
  y: number
}

/**
 * Validate the `:layer/:z/:x/:y` route params shared by both tile routes.
 * Returns the parsed params, or a human-readable error string the route
 * replies 400 with.
 */
export function parseTileParams(p: { layer: string; z: string; x: string; y: string }):
  | TileParams
  | string {
  if (!ALLOWED_LAYERS.has(p.layer)) {
    return `layer must be one of ${[...ALLOWED_LAYERS].join(', ')}`
  }
  const z = Number(p.z); const x = Number(p.x); const y = Number(p.y)
  if (!Number.isInteger(z) || z < MIN_ZOOM || z > MAX_ZOOM) return 'bad zoom'
  const max = 2 ** z
  if (!Number.isInteger(x) || x < 0 || x >= max) return 'bad x'
  if (!Number.isInteger(y) || y < 0 || y >= max) return 'bad y'
  return { layer: p.layer, z, x, y }
}

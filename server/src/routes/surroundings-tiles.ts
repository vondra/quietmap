// GET /api/tiles/:build/surroundings/:z/:x/:y.bin and .../lden-surroundings/...: one tile of the
// surroundings layer, at every pixel the surroundings a click there answers (sone, or dB for
// `lden-`). `qm-popup surroundings-tile` draws it from the build's archive of the total and the
// obstacles of the release's default year; it is the heatmap's own stream. A few tiles draw at once
// behind a short queue; a full queue answers 503, a failed drawing 500, and neither is cached.
import { access } from 'node:fs/promises'
import { join } from 'node:path'
import type { FastifyInstance } from 'fastify'
import { type Drawn, drawingQueue } from '../drawn-tiles.ts'
import { BUILD_ID, TILE_ROUTE_OPTIONS, parseTileParams, sendTile } from './heatmap-shared.ts'

/** The layer's two quantities: each one's archive of the total and the renderer's name for it. */
export const SURROUNDINGS_LAYERS = [
  { layer: 'surroundings', total: 'total', metric: 'nden' },
  { layer: 'lden-surroundings', total: 'lden-total', metric: 'lden' },
] as const

/** A view asks for about twenty tiles and one takes some tenths of a second of a core, most where
 *  buildings stand densely: eight draw at once, and the view's other tiles wait their turn. */
export const SURROUNDINGS_CONCURRENCY = 8
const QUEUE_LENGTH = 128

/** A tile is the build's and also the release's: its obstacles and the program that draws it are
 *  not in its address, so a browser keeps it a day and not, as an archive's tile, for good. */
const CACHE_CONTROL = 'public, max-age=86400'

export interface SurroundingsTilesOptions {
  popupBin: string
  preparedDir: string
  year: string
  tilesDir: string
}

export async function surroundingsTilesRoutes(app: FastifyInstance, options: SurroundingsTilesOptions): Promise<void> {
  const draw = drawingQueue(SURROUNDINGS_CONCURRENCY, QUEUE_LENGTH)
  for (const { layer, total, metric } of SURROUNDINGS_LAYERS) {
    app.get<{ Params: { build: string; z: string; x: string; y: string } }>(
      `/api/tiles/:build/${layer}/:z/:x/:y.bin`,
      TILE_ROUTE_OPTIONS,
      async (request, reply) => {
        const { build } = request.params
        if (!BUILD_ID.test(build)) return reply.code(404).send('unknown build')
        const parsed = parseTileParams({ ...request.params, layer: total })
        if (typeof parsed === 'string') return reply.code(400).send(parsed)
        const archive = join(options.tilesDir, `${total}.${build}.pmtiles`)
        let tile: Drawn
        try {
          await access(archive)
          tile = await draw(reply, options.popupBin, [
            'surroundings-tile', '--prepared', options.preparedDir, '--year', options.year, '--archive', archive, '--metric', metric,
            '--z', String(parsed.z), '--x', String(parsed.x), '--y', String(parsed.y),
          ])
        } catch (error) {
          if ((error as NodeJS.ErrnoException).code === 'ENOENT') return reply.code(404).send('no such archive')
          request.log.error({ err: error, tile: request.params, layer }, 'surroundings tile failed')
          return reply.code(500).header('Cache-Control', 'no-store').send('the tile could not be drawn')
        }
        if (tile === 'busy') return reply.code(503).header('Retry-After', '1').header('Cache-Control', 'no-store').send('the map layers are busy')
        if (tile === 'left') return reply
        return sendTile(reply, tile.length ? tile : undefined, CACHE_CONTROL)
      },
    )
  }
}

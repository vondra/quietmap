// GET /api/raster/:layer/:z/:x/:y.png: one map tile of a data layer (the terrain's elevation, forest
// and hard ground; the obstacles' buildings and noise barriers; the sources' road traffic and trains),
// drawn by `qm-raster` from the release's default year. A few tiles draw at once behind a short
// queue; a full queue answers 503, a failed drawing 500, and neither is cached.
import type { FastifyInstance } from 'fastify'
import { type Drawn, drawingQueue } from '../drawn-tiles.ts'

/** Each layer's zooms, as `qm-raster` draws them: the terrain from 10 (16 files a tile), the
 *  obstacles and the roads from 13, the railways from 11; the map enlarges zoom 16 beyond. */
export const RASTER_ZOOMS: Readonly<Record<string, readonly [number, number]>> = {
  elevation: [10, 16],
  forest: [10, 16],
  hard: [10, 16],
  buildings: [13, 16],
  barriers: [13, 16],
  traffic: [13, 16],
  trains: [11, 16],
  others: [12, 16],
}

/** A view asks for about 35 tiles a layer, all five layers 175; one draws in 3-13 ms, so 256
 *  waiting are at most about a quarter of a second behind eight drawing. */
export const RASTER_CONCURRENCY = 8
const QUEUE_LENGTH = 256

export interface RasterOptions {
  rasterBin: string
  preparedDir: string
  year: string
}

/** The tile's numbers, or `null` for a layer, zoom or position that has no tile. */
export function parseRasterTile(params: { layer: string; z: string; x: string; y: string }): [number, number, number] | null {
  const zooms = Object.hasOwn(RASTER_ZOOMS, params.layer) ? RASTER_ZOOMS[params.layer] : null
  const [z, x, y] = [params.z, params.x, params.y].map(text => (/^[0-9]{1,9}$/.test(text) ? Number(text) : NaN))
  if (!zooms || !(z >= zooms[0] && z <= zooms[1]) || !(x < 2 ** z) || !(y < 2 ** z)) return null
  return [z, x, y]
}

export async function rasterRoutes(app: FastifyInstance, options: RasterOptions): Promise<void> {
  const draw = drawingQueue(RASTER_CONCURRENCY, QUEUE_LENGTH)

  app.get<{ Params: { layer: string; z: string; x: string; y: string }; Querystring: { year?: string } }>(
    '/api/raster/:layer/:z/:x/:y.png',
    async (request, reply) => {
      if (request.query.year !== undefined && request.query.year !== options.year) {
        return reply.code(400).send({ error: 'No such map year.' })
      }
      const tile = parseRasterTile(request.params)
      if (!tile) return reply.code(400).send({ error: 'No such map tile.' })
      const [z, x, y] = tile
      let png: Drawn
      try {
        png = await draw(reply, options.rasterBin, [
          '--prepared', options.preparedDir, '--year', options.year, '--layer', request.params.layer,
          '--z', String(z), '--x', String(x), '--y', String(y),
        ])
      } catch (error) {
        request.log.error({ err: error, tile: request.params }, 'raster failed')
        return reply.code(500).send({ error: 'The map layer could not be drawn.' })
      }
      if (png === 'busy') return reply.code(503).header('Retry-After', '1').send({ error: 'The map layers are busy.' })
      if (png === 'left') return reply
      return reply.type('image/png').header('Cache-Control', 'public, max-age=3600').send(png)
    },
  )
}

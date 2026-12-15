// Serve the stored HM3 Brotli streams by range from immutable per-layer PMTiles archives.

import { join } from 'node:path'
import type { FastifyInstance } from 'fastify'
import { Compression, type PMTiles, type RangeResponse } from 'pmtiles'
import { BUILD_ID, TILE_ROUTE_OPTIONS, parseTileParams, sendTile } from './heatmap-shared.ts'
import { openArchiveServedAsStored } from './pmtiles-file.ts'

// Retain parsed directories for up to 32 immutable layer archives, 100 directories each.
const ARCHIVE_CACHE_MAX = 32
const ARCHIVE_DIRECTORIES_MAX = 100

/**
 * GET /api/tiles/:build/:layer/:z/:x/:y.bin
 *
 * Raw HM3 bytes, whole-file Brotli, `Content-Encoding: br`, addressed
 * inside an immutable build: hits AND misses get `max-age=31536000,
 * immutable` — for a published generation a missing tile is a permanent fact
 * (every cell not assessed, served as 200 + empty body so a CDN caches it),
 * and the frontend re-keys the URL on the next build anyway.
 */
export async function heatmapPmtilesRoutes(app: FastifyInstance, { tilesDir }: { tilesDir: string }): Promise<void> {
  // One PMTiles instance per (build, layer) retains parsed headers and directories.
  const archiveCache = new Map<string, Promise<PMTiles>>()

  async function readHeatmapTile(
    build: string, layer: string, z: number, x: number, y: number,
  ): Promise<RangeResponse | undefined> {
    const key = `${build}/${layer}`
    let entry = archiveCache.get(key)
    if (!entry) {
      entry = openArchiveServedAsStored(join(tilesDir, `${layer}.${build}.pmtiles`), Compression.Brotli, ARCHIVE_DIRECTORIES_MAX)
      archiveCache.set(key, entry)
      if (archiveCache.size > ARCHIVE_CACHE_MAX) {
        const oldestKey = archiveCache.keys().next().value
        if (oldestKey !== undefined) archiveCache.delete(oldestKey)
      }
    }
    try {
      return await (await entry).getZxy(z, x, y)
    } catch (error) {
      // SharedPromiseCache retains rejected leaf reads; retry with a fresh instance.
      if (archiveCache.get(key) === entry) archiveCache.delete(key)
      throw error
    }
  }

  app.get<{ Params: { build: string; layer: string; z: string; x: string; y: string } }>(
    '/api/tiles/:build/:layer/:z/:x/:y.bin',
    TILE_ROUTE_OPTIONS,
    async (req, reply) => {
      if (!BUILD_ID.test(req.params.build)) return reply.code(404).send('unknown build')
      const parsed = parseTileParams(req.params)
      if (typeof parsed === 'string') return reply.code(400).send(parsed)
      const { build } = req.params
      const { layer, z, x, y } = parsed

      let tile: RangeResponse | undefined
      try {
        tile = await readHeatmapTile(build, layer, z, x, y)
      } catch (e) {
        if ((e as NodeJS.ErrnoException).code === 'ENOENT') {
          return reply.code(404).send('no such archive')
        }
        req.log.error({ err: e, tile: req.params }, 'heatmap tile read failed')
        return reply.code(500).header('Cache-Control', 'no-store').send('archive read failed')
      }
      // The archive's bytes as they lie in its range read, uncopied.
      return sendTile(reply, tile && Buffer.from(tile.data))
    },
  )
}

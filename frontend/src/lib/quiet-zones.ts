// Quiet zones: a green wash over every heatmap pixel at or below the chosen threshold, in sone or dB.
import { TileLayer } from '@deck.gl/geo-layers'
import { BitmapLayer } from '@deck.gl/layers'

import { QUIET_RGB } from './heatmap-palette'
import { cellByte, fetchAndDecodeHM3, HM3_NO_LEVEL, HM3_SILENCE, TILE_PX, type Metric } from './hm3-decoder'
import { buildKey, HEATMAP_LAYERS, sourceOf, tileUrl, type TileBuilds } from './tile-urls'

/** The wash's pixel, its four bytes as one word (@ ~0.43). */
const QUIET_PIXEL = new Uint32Array(Uint8ClampedArray.of(...QUIET_RGB, 110).buffer)[0]

// Display floor for the wash — zoomed further out the green blobs read as
// noise, not places (the `total` data itself goes down to z2).
const MIN_VIEW_ZOOM = 5

/** A tile's decoded levels: its cells, or one silent cell for the whole of a tile absent from the archive. */
type QuietTile = { cells: Uint8Array }

/** The total's green mask, after the noise heatmap and before its shared data/label anchor. */
export function makeQuietZonesLayer(
  metric: Metric, threshold: number, build: TileBuilds, beforeId: string | undefined, zoomOffset: number,
) {
  const maxByte = cellByte(metric, threshold)
  const total = sourceOf(HEATMAP_LAYERS, metric)!
  return new TileLayer<QuietTile | null>({
    // A generation flip must discard cached tiles for the previous total.
    id: `quiet-zones-${buildKey(build, total)}`,
    ...(beforeId ? { beforeId } : {}),
    // Without an extent, deck hides the wash below this zoom after adding the offset.
    minZoom: MIN_VIEW_ZOOM + zoomOffset,
    zoomOffset,
    // deck upscales the base texture for deeper viewport zooms.
    maxZoom: build.zoom,
    tileSize: TILE_PX,
    // Two 24-tile desktop views. A slider change rebuilds a 1 MiB mask per cached tile.
    maxCacheSize: 48,
    // A loaded child's transparent cells must not show green through from a coarser parent.
    refinementStrategy: 'no-overlap',
    // getTileData returns the raw decoded cells (threshold-independent), so a
    // threshold change keeps the tile cache instead of refetching. The object
    // wrapper is required — deck.gl's TileLayer mishandles a bare typed array
    // as tile data (it never reaches renderSubLayers as-is).
    getTileData: async ({ index, signal }) => {
      const url = tileUrl(build, total, index.z, index.x, index.y)
      try {
        const decoded = await fetchAndDecodeHM3(url, signal)
        return { cells: decoded?.cells ?? Uint8Array.of(HM3_SILENCE) }
      } catch (err) {
        if ((err as DOMException)?.name === 'AbortError') throw err
        return null
      }
    },
    // Dragging the slider re-masks the cached tiles (CPU only) rather than
    // refetching the network — only renderSubLayers re-runs on a threshold change.
    updateTriggers: { renderSubLayers: [maxByte] },
    renderSubLayers: (props) => {
      const data = props.data as QuietTile | null
      if (!data) return null
      const { west, south, east, north } = props.tile.bbox as {
        west: number; south: number; east: number; north: number
      }
      return new BitmapLayer({
        id: `${props.id}-bitmap`,
        // Coplanar raster meshes differ when tilted; their map order determines visibility.
        parameters: { depthCompare: 'always' },
        image: quietMaskToImageData(data.cells, maxByte),
        bounds: [west, south, east, north],
      })
    },
  })
}

/**
 * Paint cells with a level byte ≤ `maxByte` green, silence among them; leave
 * the rest transparent, a building without a level too.
 */
function quietMaskToImageData(cells: Uint8Array, maxByte: number): ImageData {
  // One word a pixel: a slider step re-masks every cached tile on the main thread.
  const pixels = new Uint32Array(cells.length), side = Math.sqrt(cells.length)
  for (let i = 0; i < cells.length; i++) {
    const byte = cells[i]
    if (byte !== HM3_NO_LEVEL && (byte === HM3_SILENCE || byte <= maxByte)) pixels[i] = QUIET_PIXEL
  }
  return new ImageData(new Uint8ClampedArray(pixels.buffer), side, side)
}

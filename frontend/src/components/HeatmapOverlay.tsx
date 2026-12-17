// Noise and quiet-area rasters share one map overlay beneath data and labels.
import { useCallback, useEffect, useRef, useState } from 'react'
import { MapboxOverlay } from '@deck.gl/mapbox'
import { TileLayer } from '@deck.gl/geo-layers'
import { BitmapLayer } from '@deck.gl/layers'
import { useMap } from 'react-map-gl/maplibre'

import { TILE_PX, type Metric } from '../lib/hm3-decoder'
import { PREVIEW_DELTA } from '../lib/hm3-compose'
import { displayedTileZoom } from '../lib/hm3-sample'
import { lngLatToTileFloat, wrapTileX } from '../lib/tile-math'
import { MIN_ZOOM, WORLD_EXTENT, buildKey, publishes, tileUrl, useTileBuild, type HeatmapSource, type TileBuilds } from '../lib/tile-urls'
import { loadTileProgressively, fetchAncestor, ancestorAsked, type HeatTile } from '../lib/progressive-tile-loader'
import { compositeSig, baseRange, buildComposite, type Composite } from '../lib/tile-composite'
import { overlayAnchorId } from '../utils/overlay-anchor'
import { lowestDataLayerId } from '../lib/data-layers'
import { makeQuietZonesLayer } from '../lib/quiet-zones'

interface Props {
  /** The total or one layer; `null` hides the noise raster. */
  source: HeatmapSource | null
  metric: Metric
  zoomOffset: number
  /** The total's quiet threshold in the selected quantity; null hides the green mask. */
  quietThreshold: number | null
}

// Display zoom at/above which we stitch ONE composite image (no internal tile
// borders → no seam) instead of the per-tile TileLayer: one level past the
// published base zoom, so it starts exactly where deck runs out of native
// levels.
function overzoomFrom(build: TileBuilds): number {
  return build.zoom + 1
}
// Decoded-tile cache bound. Each cached tile holds a TILE_PX² RGBA ImageData
// (~1 MiB CPU heap) plus its GPU texture, so 192 ≈ 192 MiB decoded heap and
// comparable GPU memory; deck may transiently exceed it for visible/selected
// tiles. 192 ≈ 4-5 desktop screenfuls, deep enough for the ancestor fallback
// ladder (deck never evicts a visible fallback tile).
const MAX_CACHE_TILES = 192


/**
 * Render the noise heatmap with TWO modes, switched by zoom:
 *
 *  - **Normal zoom (up to the published base zoom):** deck.gl `TileLayer` of
 *    per-tile `BitmapLayer`s. deck owns viewport tile selection, fetch, cache and
 *    parent-tile fallback — fast and native. At native resolution the per-tile seam is sub-pixel.
 *  - **Over-zoom (one level past it):** ONE stitched composite `BitmapLayer` over the few
 *    base-zoom tiles under the viewport. A single texture has no internal borders, so
 *    the seam that per-tile clamp-to-edge sampling shows when magnified is gone.
 *    Few tiles at this zoom, so the stitch is cheap.
 *
 * Each tile (and the composite) is fetched as static `.bin`, decoded +
 * palette-mapped to `ImageData` in the browser — server stays a dumb
 * static/CDN reader. Interleaved overlay + a
 * `beforeId` beneath the data layers and the first label layer keeps both on top.
 */
export default function HeatmapOverlay({ source, metric, quietThreshold, zoomOffset }: Props): null {
  const { current: mapRef } = useMap()
  // Generation snapshot: a build flip re-renders and re-keys every layer; the
  // snapshot is passed explicitly into URL builders so no fetch closure ever
  // reads newer module state than the layer it feeds (no mixed generations).
  const build = useTileBuild()
  const [overlay, setOverlay] = useState<MapboxOverlay | null>(null)
  const anchor = useRef<string | undefined>(undefined)
  // The stitched over-zoom composite. `sig` is the source + base-zoom-range key
  // it was built for, so a pan within the same tiles skips the rebuild.
  const composite = useRef<(Composite & { sig: string }) | null>(null)
  // Bumped before each build so a slow stitch can't overwrite a newer one.
  const buildSeq = useRef(0)
  const applyRef = useRef<() => void>(() => {})
  const pending = useRef(false)
  const mounted = useRef(true)
  useEffect(() => {
    mounted.current = true
    return () => { mounted.current = false }
  }, [])

  // Progressive-refine repaint: a tile whose late layers landed swapped its
  // image in place — bump the trigger and re-apply (coalesced per frame) so
  // deck re-runs renderSubLayers and uploads the new ImageData.
  const refineSeq = useRef(0)
  const refinePending = useRef(false)
  const onRefined = useCallback(() => {
    refineSeq.current++
    if (refinePending.current) return
    refinePending.current = true
    requestAnimationFrame(() => {
      refinePending.current = false
      if (mounted.current) applyRef.current()
    })
  }, [])
  // Live progressive tails + the loaded-tile registry of the CURRENT tile
  // layer. deck never aborts a tile it already resolved and never calls
  // onTileUnload when finalizing a whole layer — so a layer swap (build/source
  // re-key, composite mode, unmount) must cancel the tails here. `loaded`
  // mirrors deck's session cache (z/x/y keys) so the ancestor preview can
  // yield to deck's own better fallback (exact zoom > z−1 > z−2 > … > coarse
  // preview > blank).
  const tileTails = useRef<{
    key: string
    aborts: Set<() => void>
    loaded: Set<string>
    /** In-flight request token per tile key — a resolve registers in `loaded`
     *  only while ITS token is still current (deck can evict a pending tile
     *  without aborting it, and it holds its own wrapper promise, so promise
     *  identity cannot be used to detect that). */
    inFlight: Map<string, symbol>
  }>({ key: '', aborts: new Set(), loaded: new Set(), inFlight: new Map() })
  const dropTileTails = useCallback((nextKey: string) => {
    if (tileTails.current.key === nextKey) return
    for (const abort of tileTails.current.aborts) abort()
    tileTails.current.aborts.clear()
    tileTails.current.loaded.clear()
    tileTails.current.inFlight.clear()
    tileTails.current.key = nextKey
  }, [])
  useEffect(() => () => dropTileTails(''), [dropTileTails])

  // The first view's own tiles, base map and noise, come before those fetched around it (the over-zoom
  // composite with its margin, the ancestor ring): on a slow link they shared it and were most of its bytes.
  const firstViewIn = useRef(false)
  const noiseViewIn = useRef(false)
  const onNoiseViewLoad = useCallback(() => { noiseViewIn.current = true }, [])

  // One interleaved MapboxOverlay (shares MapLibre's GL context), detached on WebGL context loss
  // (freeing cached tiles while lost and avoiding cross-context GL deletes) and rebuilt on restore.
  useEffect(() => {
    if (!mapRef) return
    const map = mapRef.getMap()
    let current: MapboxOverlay | null = null
    const detach = () => {
      if (!current) return
      map.removeControl(current)
      current = null
      dropTileTails('')
      setOverlay(null)
    }
    const attach = () => {
      detach()
      current = new MapboxOverlay({ interleaved: true, layers: [] })
      map.addControl(current)
      setOverlay(current)
    }
    attach()
    map.on('webglcontextlost', detach)
    map.on('webglcontextrestored', attach)
    return () => {
      map.off('webglcontextlost', detach)
      map.off('webglcontextrestored', attach)
      detach()
    }
  }, [mapRef, dropTileTails])

  // Pick the mode by zoom and push the deck layers. Cheap — no fetch (the
  // composite is built in `update`); also handles anchor changes.
  const apply = useCallback(() => {
    if (!overlay || !mapRef) return
    const map = mapRef.getMap()
    // MapLibre clears map.style between webglcontextlost and webglcontextrestored; an unloaded
    // style after restore is safe because MapboxOverlay saves layers and replays on styledata.
    if (!map.style) return
    const beforeId = anchor.current
    const layers = []
    // No published build yet (manifest still resolving) → no tile layers; the
    // store notification re-renders us the moment it lands.
    if (source !== null && build !== null) {
      const c = composite.current
      const overzoom = map.getZoom() >= overzoomFrom(build)
      // Paint the stitched composite ONLY while its `sig` matches the live view.
      // After a layer toggle (or a pan/zoom that out-raced its rebuild) the cached
      // composite is for the wrong source/range — fall back to the per-tile
      // TileLayer (correct data, maybe a faint seam) rather than paint stale tiles,
      // until `update` rebuilds the matching composite.
      if (overzoom && c && c.sig === compositeSig(build, source, baseRange(map.getBounds(), build))) {
        dropTileTails('') // the tile layer is gone — its tails must not linger
        layers.push(new BitmapLayer({
          id: 'hm3-composite',
          image: c.image,
          bounds: c.bounds,
          beforeId,
          textureParameters: { minFilter: 'linear', magFilter: 'linear' },
        }))
      } else {
        // Offset is part of the registry key AND the layer id: a grid change must
        // re-key the layer (deck won't recompute tile selection on an options
        // change alone) and start a fresh loaded/tails registry with it.
        dropTileTails(`${buildKey(build, source)}-o${zoomOffset}`)
        layers.push(makeHeatmapTileLayer(
          build, source, beforeId, refineSeq.current, onRefined,
          tileTails.current, zoomOffset, onNoiseViewLoad,
        ))
      }
    } else {
      dropTileTails('') // no source (or no build) removes the layer too
    }
    if (build !== null && quietThreshold !== null && publishes(build, metric)) {
      layers.push(makeQuietZonesLayer(metric, quietThreshold, build, beforeId, zoomOffset))
    }
    overlay.setProps({ layers })
  }, [overlay, mapRef, build, source, metric, quietThreshold, onRefined, dropTileTails, zoomOffset, onNoiseViewLoad])
  applyRef.current = apply
  // Slider, quantity and grid changes need a repaint without a camera move.
  useEffect(() => { apply() }, [apply])

  // Rebuild the over-zoom composite (only past the composite threshold, only when the base
  // range/source changed) then re-apply. Coalesced to one run per frame. Below it this is
  // just a re-apply (deck drives the TileLayer itself).
  const update = useCallback(() => {
    if (pending.current) return
    pending.current = true
    requestAnimationFrame(async () => {
      pending.current = false
      const map = mapRef?.getMap()
      if (!map || !mounted.current) return
      if (build !== null && source !== null && firstViewIn.current && map.getZoom() >= overzoomFrom(build)) {
        const range = baseRange(map.getBounds(), build)
        const sig = compositeSig(build, source, range)
        if (composite.current?.sig !== sig) {
          // Re-apply NOW so the stale composite (built for the old source/range)
          // stops painting immediately — `apply`'s sig guard falls back to the
          // per-tile TileLayer — instead of lingering on screen for the ~100ms the
          // rebuild takes. The matching composite is painted by the apply below.
          applyRef.current()
          const seq = ++buildSeq.current
          const built = await buildComposite(range, source, build, () => seq !== buildSeq.current)
          if (!mounted.current || seq !== buildSeq.current) return // unmounted or superseded
          composite.current = built ? { ...built, sig } : null
        }
      }
      applyRef.current()
    })
  }, [mapRef, source, build])

  useEffect(() => { update() }, [update])

  // MapLibre is idle once its own tiles are in and the frame that drew deck's is painted.
  useEffect(() => {
    const map = mapRef?.getMap()
    if (!map) return
    const openWhenFirstViewIn = () => {
      if (firstViewIn.current || !noiseViewIn.current) return
      firstViewIn.current = true
      update()
    }
    map.on('idle', openWhenFirstViewIn)
    return () => { map.off('idle', openWhenFirstViewIn) }
  }, [mapRef, update])

  // Re-apply + rebuild the composite after the viewport settles.
  useEffect(() => {
    if (!mapRef) return
    const map = mapRef.getMap()
    map.on('moveend', update)
    return () => {
      map.off('moveend', update)
    }
  }, [mapRef, update])

  // Idle ancestor prefetch: once the viewport settles, and not before the
  // first view is in, quietly pull the 3×3 ring of ancestor tiles around the
  // view plus the centre block one zoom deeper — memoized, low-priority,
  // ≤10 requests fired 600 ms after the map stops (deliberately outside deck's
  // request budget) — so ANY pan or zoom direction already has its blurry
  // preview in memory.
  const prefetchTimer = useRef(0)
  useEffect(() => {
    if (!mapRef || build === null || source === null) return
    const map = mapRef.getMap()
    const prefetchRing = () => {
      window.clearTimeout(prefetchTimer.current)
      prefetchTimer.current = window.setTimeout(() => {
        if (!firstViewIn.current) return prefetchRing()
        const z = displayedTileZoom(build, map.getZoom(), zoomOffset)
        const pz = z - PREVIEW_DELTA
        if (pz < MIN_ZOOM) return
        const center = map.getCenter()
        const [fx, fy] = lngLatToTileFloat(center.lng, center.lat, pz)
        const span = 2 ** pz
        for (let dy = -1; dy <= 1; dy++) {
          const ay = Math.floor(fy) + dy
          if (ay < 0 || ay >= span) continue
          for (let dx = -1; dx <= 1; dx++) {
            const ax = wrapTileX(Math.floor(fx) + dx, pz)
            void fetchAncestor(tileUrl(build, source, pz, ax, ay))
          }
        }
        // Zoom-in ahead: the centre ancestor block ONE level deeper, so the
        // first wheel step also finds its preview waiting (zoom-out ancestors
        // are already cached from the way down). moveend fires after zooms
        // too, so the ring itself re-targets on every zoom change.
        if (pz + 1 <= build.zoom - PREVIEW_DELTA) {
          const deepSpan = 2 ** (pz + 1)
          const [zx, zy] = lngLatToTileFloat(center.lng, center.lat, pz + 1)
          const ax = wrapTileX(Math.floor(zx), pz + 1)
          const ay = Math.floor(zy)
          if (ay >= 0 && ay < deepSpan) {
            void fetchAncestor(tileUrl(build, source, pz + 1, ax, ay))
          }
        }
      }, 600)
    }
    map.on('moveend', prefetchRing)
    prefetchRing()
    return () => {
      window.clearTimeout(prefetchTimer.current)
      map.off('moveend', prefetchRing)
    }
  }, [mapRef, build, source, zoomOffset])

  // The heatmap's z-anchor (beforeId): beneath the data layers when any is on, else beneath the
  // labels and the app's own layers.
  useEffect(() => {
    if (!mapRef) return
    const map = mapRef.getMap()
    const sync = () => {
      const style = map.getStyle()
      const id = lowestDataLayerId(style?.layers) ?? overlayAnchorId(style)
      if (id !== anchor.current) {
        anchor.current = id
        applyRef.current()
      }
    }
    sync()
    map.on('styledata', sync)
    return () => {
      map.off('styledata', sync)
    }
  }, [mapRef])

  return null
}

/** Per-tile heatmap as a deck `TileLayer` (used below the over-zoom threshold).
 *  `build` is the generation SNAPSHOT this layer is constructed for — both the
 *  id (deck's cache key) and every fetch URL use it, so the layer can never mix
 *  generations even if the module-level build advances mid-flight. */
function makeHeatmapTileLayer(
  build: TileBuilds,
  source: HeatmapSource,
  beforeId: string | undefined,
  refineSeq: number,
  onRefined: () => void,
  registry: { aborts: Set<() => void>; loaded: Set<string>; inFlight: Map<string, symbol> },
  zoomOffset: number,
  onViewportLoad: () => void,
) {
  const { aborts: tails, loaded, inFlight } = registry
  return new TileLayer<HeatTile | null>({
    id: `hm3-tiles-${buildKey(build, source)}-o${zoomOffset}`,
    // beforeId on the TileLayer (NOT its sublayers): MapboxOverlay slots only the
    // top-level deck layer; the tile BitmapLayers draw inside it. Spread because
    // _TileLayerProps doesn't type beforeId though MapboxOverlay reads it at runtime.
    ...(beforeId ? { beforeId } : {}),
    minZoom: MIN_ZOOM,
    // The published base zoom is the native tile ceiling: deck requests no
    // index below it and over-zooms the deepest level itself past it.
    maxZoom: build.zoom,
    zoomOffset,
    // Without an extent deck renders NOTHING once the computed tile zoom drops
    // below minZoom; with one it clamps to minZoom and scales the z2 world
    // tiles instead (deck getTileIndices contract).
    extent: WORLD_EXTENT,
    tileSize: TILE_PX,
    maxCacheSize: MAX_CACHE_TILES,
    // One fetch+decode per tile, so allow more in flight → faster fill.
    maxRequests: 12,
    // 'no-overlap', NOT 'best-available': the palette is highly opaque, so
    // best-available's brief parent+child overlap during a zoom double-draws the
    // colour → a dark flash. no-overlap never overlaps them.
    refinementStrategy: 'no-overlap',
    onViewportLoad,
    getTileData: ({ index, signal }) => {
      const { x, y, z } = index
      const wx = wrapTileX(x, z)
      const url = tileUrl(build, source, z, wx, y)
      // Fallback policy: exact zoom > deck's cached z−1 > z−2 > … > coarse
      // preview > blank. If ANY nearby ancestor is already session-loaded,
      // skip the preview — deck's no-overlap refinement keeps painting that
      // sharper ancestor until this tile's data lands (an empty resolved
      // ancestor counts too: blank IS its truth).
      const deckFallback = () => {
        for (let d = 1; d <= 6 && z - d >= MIN_ZOOM; d++) {
          if (loaded.has(`${z - d}/${wx >> d}/${y >> d}`)) return true
        }
        return false
      }
      const deckHasFallback = deckFallback()
      // z−Δ ancestor for the instant preview (shallow zooms are the warm band
      // itself — no preview needed or possible below the z2 floor), only one
      // the ring already asked: one asked now shares the link with this tile
      // and comes no sooner.
      const pz = z - PREVIEW_DELTA
      const mask = (1 << PREVIEW_DELTA) - 1
      const previewUrl = tileUrl(build, source, pz, wx >> PREVIEW_DELTA, y >> PREVIEW_DELTA)
      const preview = !deckHasFallback && pz >= MIN_ZOOM && ancestorAsked(previewUrl)
        ? { url: previewUrl, blockX: wx & mask, blockY: y & mask }
        : null
      const key = `${z}/${wx}/${y}`
      const token = Symbol(key)
      inFlight.set(key, token)
      return loadTileProgressively(url, signal, onRefined, tails, preview, deckFallback).then((data) => {
        // Register only while THIS request is still the current one for the
        // key — a tile evicted while pending (or superseded by a newer
        // request) must not become a ghost ancestor.
        if (inFlight.get(key) === token) {
          inFlight.delete(key)
          loaded.add(key)
        }
        return data
      })
    },
    // Bumped by onRefined when a tile's sharp data lands — deck re-runs
    // renderSubLayers, and only mutated tiles carry a NEW ImageData reference
    // (unchanged tiles keep their texture; the sublayer descriptors of the
    // visible set are recreated, a few ms coalesced to one frame per wave).
    updateTriggers: { renderSubLayers: refineSeq },
    // deck can no longer abort a tile once it resolved (see
    // loadTileProgressively) — cancel the progressive tail ourselves when the
    // tile leaves the cache, so evicted tiles stop fetching and repainting.
    onTileUnload: (tile) => {
      const { x, y, z } = tile.index
      const key = `${z}/${wrapTileX(x, z)}/${y}`
      loaded.delete(key)
      inFlight.delete(key) // a pending resolve loses its token → never registers
      const d = tile.data
      if (!d) return
      // A still-pending tile can be evicted without deck aborting it — cancel
      // its tail the moment it resolves instead of letting it refine a ghost.
      if (d instanceof Promise) void d.then((t) => t?.abortRefine?.()).catch(() => {})
      else d.abortRefine?.()
    },
    renderSubLayers: (props) => {
      const data = props.data as HeatTile | null
      if (!data) return null
      const { west, south, east, north } = props.tile.bbox as {
        west: number; south: number; east: number; north: number
      }
      return new BitmapLayer({
        id: `${props.id}-bitmap`,
        image: data.image,
        bounds: [west, south, east, north],
        textureParameters: { minFilter: 'linear', magFilter: 'linear' },
      })
    },
  })
}

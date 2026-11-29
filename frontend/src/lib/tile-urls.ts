// Track compatible published HM3 generations and form immutable per-layer tile URLs.
//
// GENERATION-SNAPSHOT CONTRACT: the
// build is delivered to components ONLY as a subscribed snapshot
// (`useTileBuild`) and passed EXPLICITLY into `tileUrl` — never read from
// module state inside a fetch closure. Every deck.gl layer id / tile cache is
// therefore keyed by exactly the generation it was constructed for: a
// mid-session flip re-renders (store notification) and re-keys the layers,
// instead of old layer instances silently fetching new-build tiles into their
// old caches (mixed generations on one screen).
//
// No published build (before the manifest resolves, or a server without
// tiles) = `null` = the tile layers simply don't mount.

import { useSyncExternalStore } from 'react'
import { HM3_MANIFEST_URL, type Metric } from './hm3-decoder.ts'
import { MAP_YEAR } from './map-year.ts'

// The toggleable noise layers of the heatmap, each its own tile tree. All share
// the same HM3 format and loudness palette, so the tile fetch/decode
// loop is layer-agnostic. `total` (every layer together, one fetch) is a tile
// source but no toggle; two to five layers are a combination of their tiles.
export const HEATMAP_LAYERS = [
  'road',
  'railway',
  'industrial',
  'building',
  'ship',
  'aircraft',
] as const

export type HeatmapLayer = (typeof HEATMAP_LAYERS)[number]
/** Two to five layers shown together: their ids in the panel's order, joined by `+`. */
export type LayerCombination = `${HeatmapLayer}+${string}`
/** The archives a source reads: Nden's by the layer ids, Lden's by the same with `lden-` before
 *  each (the packer's `Metric::archive_layer`). */
export type HeatmapSource = HeatmapLayer | 'total' | 'surroundings' | LayerCombination | `lden-${string}`

/** The source showing `layers` (in the panel's order) in `metric`: every layer the total, one its
 *  own tiles, several their combination; none nothing. */
export function sourceOf(layers: readonly HeatmapLayer[], metric: Metric): HeatmapSource | null {
  if (layers.length === 0) return null
  const ids: readonly string[] = layers.length === HEATMAP_LAYERS.length ? ['total'] : layers
  return ids.map(id => (metric === 'lden' ? `lden-${id}` : id)).join('+') as HeatmapSource
}

/** The surroundings layer in `metric`: at every pixel the surroundings a click there answers, drawn
 *  by the server from the total's tiles. */
export function surroundingsOf(metric: Metric): HeatmapSource {
  return metric === 'lden' ? 'lden-surroundings' : 'surroundings'
}

/** The build a tile source's tiles belong to: its archive's, and for the surroundings that of the
 *  total they are drawn from. */
function buildOf(builds: TileBuilds, layer: string): string {
  return builds.byLayer[layer.replace(/surroundings$/, 'total')] ?? builds.latest
}

/** Whether a build publishes `metric`: Nden always, Lden once squares were painted with it. */
export function publishes(builds: TileBuilds, metric: Metric): boolean {
  return metric === 'nden' || 'lden-total' in builds.byLayer
}

/** A combination's address joins its layers' tile URLs with this (no URL holds it):
 *  `fetchSourceTile` reads each and combines them. */
export const LAYER_URL_SEPARATOR = ' '

// EVERY layer pyramids down to z2 — a single-layer view at world zoom is a
// first-class use case (deck's TileLayer renders NOTHING below its minZoom, so
// a deeper floor would blank e.g. roads-only at z4). The TOP of the band is
// not a constant: it is the zoom the published world was painted at,
// delivered per manifest as `TileBuilds.zoom`.
export const MIN_ZOOM = 2

// Web-Mercator world bounds for the tile layers' `extent` prop — deck only
// under-zooms (clamps a too-low tile zoom up to minZoom) when an extent is
// present; without one, world views below z≈1.5 render nothing at all.
export const WORLD_EXTENT: [number, number, number, number] = [-180, -85.051129, 180, 85.051129]

const BUILD_ID = /^b\d+$/
const MANIFEST_POLL_MS = 10 * 60 * 1000

/** The published generation set: `latest` labels the manifest as a whole and
 *  keys deck layer ids / composite signatures; `byLayer` carries each layer's
 *  OWN build — a partial republish (e.g. road-only b547 over a b546 world)
 *  flips only that layer's URLs, and the untouched layers re-fetch straight
 *  from the browser's immutable cache. */
export interface TileBuilds {
  latest: string
  byLayer: Record<string, string>
  /** The zoom the published world was painted at: the deepest level that
   *  exists natively, everything below it a pyramid level of the same paint.
   *  Rides the SAME snapshot as the builds, so a republish that changes it
   *  re-keys every deck layer id and composite signature. */
  zoom: number
}

let currentBuilds: TileBuilds | null = null
const listeners = new Set<() => void>()

/** The current tile generations, or `null` before any manifest resolves —
 *  subscribe, snapshot, pass down; render no tile layers while `null`. */
export function useTileBuild(): TileBuilds | null {
  return useSyncExternalStore(subscribe, snapshot)
}

function subscribe(cb: () => void): () => void {
  listeners.add(cb)
  return () => listeners.delete(cb)
}

function snapshot(): TileBuilds | null {
  return currentBuilds
}

/**
 * URL for one HM3 tile of `source` (a layer id, 'total' or a combination) — the caller
 * passes the snapshot its layer was constructed with; the URL carries the
 * SOURCE's own build so partial republishes stay per-layer exact.
 */
export function tileUrl(builds: TileBuilds, source: string, z: number, x: number, y: number): string {
  return source
    .split('+')
    .map(layer => `/api/tiles/${buildOf(builds, layer)}/${layer}/${z}/${x}/${y}.bin`)
    .join(LAYER_URL_SEPARATOR)
}

/**
 * Cache-identity string for a source: its own build, plus the published base
 * zoom. Deck layer ids and composite signatures key on THIS, not on `latest` —
 * so a partial flip re-keys exactly the layer whose archive changed (the others
 * keep their deck tile cache), and a same-`latest` sequential partial still
 * re-keys the layer it republished.
 */
export function buildKey(builds: TileBuilds, source: string): string {
  const layerBuilds = source.split('+').map(layer => buildOf(builds, layer))
  return `${source}:${layerBuilds.join(',')}|z${builds.zoom}`
}

/**
 * Resolve and track the current build. Fire once (non-blocking) at app boot;
 * re-polls every 10 minutes and when the tab becomes visible again.
 *
 * A session never downgrades to `null` once a build is known: a published
 * generation is immutable and stays servable, so a later manifest 404/error
 * keeps the last known build.
 */
export async function initTileBuild(): Promise<void> {
  if (pollingStarted) return
  pollingStarted = true
  setInterval(() => void refreshTileBuild(), MANIFEST_POLL_MS)
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') void refreshTileBuild()
  })
  await refreshTileBuild()
}

let pollingStarted = false

/** Parse a published HM3 manifest, refusing one whose map year differs from this bundle. */
export function parseTileManifest(raw: unknown, expectedYear = MAP_YEAR): TileBuilds | null {
  if (!raw || typeof raw !== 'object') return null
  const manifest = raw as {
    year?: unknown
    build?: unknown
    zoom?: unknown
    layers?: Record<string, { build?: unknown }>
  }
  if (manifest.year !== expectedYear) return null
  if (typeof manifest.build !== 'string' || !BUILD_ID.test(manifest.build)) return null
  // A manifest without a usable base zoom is not servable at all: every tile
  // request needs the top of the band. Keep the current snapshot instead.
  if (!Number.isInteger(manifest.zoom) || (manifest.zoom as number) < MIN_ZOOM) return null
  const byLayer: Record<string, string> = {}
  for (const [layer, entry] of Object.entries(manifest.layers ?? {})) {
    byLayer[layer] =
      typeof entry?.build === 'string' && BUILD_ID.test(entry.build) ? entry.build : manifest.build
  }
  return { latest: manifest.build, byLayer, zoom: manifest.zoom as number }
}

async function refreshTileBuild(): Promise<void> {
  try {
    const res = await fetch(HM3_MANIFEST_URL, { cache: 'no-cache' })
    if (!res.ok) return // nothing published yet → stay as-is
    const next = parseTileManifest(await res.json())
    if (!next) return
    if (JSON.stringify(next) !== JSON.stringify(currentBuilds)) {
      currentBuilds = next
      for (const cb of listeners) cb()
    }
  } catch {
    // Network hiccup — keep the current builds; the next poll retries.
  }
}

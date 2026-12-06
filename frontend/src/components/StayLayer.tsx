// Places to stay on the map: a dot for every place with a room for the visitor's stay and its price
// of a night above it wherever the labels do not collide (the most reviewed first), asked for every
// view the map settles on, kept while it moves and until its price expires. A click on one opens it
// (DetailPopup asks `stayAt`). Price and quiet filter those pins locally.
// One search per mount: MapView mounts it anew for a new search.
import { useEffect, useMemo, useState } from 'react'
import { belowPrice, stayInView } from '../lib/stay-filters'
import { useStayNoise } from '../hooks/useStayNoise'
import type { Metric } from '../lib/hm3-decoder'
import { Layer, Source, useMap } from 'react-map-gl/maplibre'
import type { Map as MapLibreMap } from 'maplibre-gl'
import { LABEL_FONT } from '../utils/basemaps'
import {
  firstCheckin, STAY_DOT_LAYER as DOTS, STAY_MIN_ZOOM, stayFeatures, stayOfFeature, stayRequests, viewFootprint, withStays,
  type Stay, type StaySearch, type ViewBox,
} from '../lib/stays'

const PRICES = 'stays-price'
const PINS = [DOTS, PRICES]
/** A dot's drawn radius with its ring; a finger (a coarse pointer) reaches one from further. A
 *  mouse click beside a dot opens the popup there, the map's purpose. */
const DOT_PX = 6
const FINGER_PX = 12
/** How long the map rests before its view asks: a burst of wheel zooms is one search of Stay22's 150
 *  a minute, not one per step. */
const REST_MS = 300

/** The server's answer for a box. */
interface StayAnswer {
  listings: Omit<Stay, 'nights' | 'currency' | 'expires'>[]
  nights: number
  currency: string
  /** Seconds the places have left. */
  expiresIn: number
  /** What part of the search failed, when the rest is answered. */
  failure: string | null
}

/** The place whose pin is under a map point, if any, as it is seen: the price label clicked (labels
 *  lie over the dots), else the nearest dot within reach, in the world copy the click is in. */
export function stayAt(map: MapLibreMap, point: { x: number; y: number }): Stay | null {
  if (!map.style || !map.getLayer(DOTS)) return null
  const [label] = map.queryRenderedFeatures([point.x, point.y], { layers: [PRICES] })
  if (label) return stayOfFeature(label)
  const reach = window.matchMedia('(pointer: coarse)').matches ? FINGER_PX : DOT_PX
  const clicked = map.unproject([point.x, point.y]).lng
  let nearest: { stay: Stay; pixels: number } | null = null
  for (const dot of map.queryRenderedFeatures([[point.x - reach, point.y - reach], [point.x + reach, point.y + reach]], { layers: [DOTS] })) {
    const stay = stayOfFeature(dot)
    const at = map.project([stay.lng + 360 * Math.round((clicked - stay.lng) / 360), stay.lat])
    const pixels = Math.hypot(at.x - point.x, at.y - point.y)
    if (pixels <= reach && (!nearest || pixels < nearest.pixels)) nearest = { stay, pixels }
  }
  return nearest?.stay ?? null
}

export default function StayLayer({ search, maxPrice, metric, quietThreshold }: {
  search: StaySearch
  maxPrice: number | null
  metric: Metric
  quietThreshold: number | null
}) {
  const { current: mapRef } = useMap()
  const [view, setView] = useState<ViewBox | null>(null)
  const [pins, setPins] = useState<Stay[]>([])
  const [status, setStatus] = useState<{ loading: boolean; failure: string | null }>({ loading: true, failure: null })

  // The view the map settles on, and a pointer over a pin that shows it opens.
  useEffect(() => {
    if (!mapRef) return
    const map = mapRef.getMap()
    let resting: ReturnType<typeof setTimeout> | undefined
    const settle = () => {
      clearTimeout(resting)
      resting = setTimeout(() => {
        const canvas = map.getCanvas()
        setView(viewFootprint(map.getCenter(), map.getZoom(), map.getBearing(), canvas.clientWidth, canvas.clientHeight))
      }, REST_MS)
    }
    const pointer = () => { map.getCanvas().style.cursor = 'pointer' }
    const away = () => { map.getCanvas().style.cursor = '' }
    // MapLibre's layer-filtered mouseenter/mouseleave delegate calls map.getLayer on every
    // mousemove, which throws while map.style is null during a WebGL context loss.
    const unbindHover = () => {
      map.off('mouseenter', PINS, pointer)
      map.off('mouseleave', PINS, away)
      away()
    }
    const bindHover = () => {
      unbindHover()
      map.on('mouseenter', PINS, pointer)
      map.on('mouseleave', PINS, away)
    }
    settle()
    map.on('moveend', settle)
    if (map.style) bindHover()
    map.on('webglcontextlost', unbindHover)
    map.on('webglcontextrestored', bindHover)
    return () => {
      clearTimeout(resting)
      map.off('moveend', settle)
      map.off('webglcontextlost', unbindHover)
      map.off('webglcontextrestored', bindHover)
      unbindHover()
    }
  }, [mapRef])

  // Every settled view asks for its places (a box a side of the antimeridian). Each answer adds to
  // the pins, a late one too; the status is the current view's. When Stay22 is asked too often, the
  // view asks again after the seconds the server names.
  const expiredDates = search.checkin < firstCheckin()
  const zoomedIn = view != null && view.zoom >= STAY_MIN_ZOOM
  useEffect(() => {
    if (!view || view.zoom < STAY_MIN_ZOOM || expiredDates) return
    let current = true
    let retry: ReturnType<typeof setTimeout> | undefined
    const failures: string[] = []
    setStatus({ loading: true, failure: null })
    void Promise.all(stayRequests(view, search).map(async request => {
      try {
        const response = await fetch(request)
        const body = await response.json().catch(() => null) as Partial<StayAnswer> & { error?: string } | null
        const wait = Number(response.headers.get('retry-after'))
        if (wait > 0 && current && retry === undefined) retry = setTimeout(() => setView(view => view && { ...view }), wait * 1000)
        if (!response.ok || !body?.listings) throw new Error(body?.error ?? `The server answered HTTP ${response.status}.`)
        const answer = body as StayAnswer
        const expires = Date.now() + answer.expiresIn * 1000
        setPins(pins => withStays(pins, answer.listings.map(listing => ({ ...listing, nights: answer.nights, currency: answer.currency, expires }))))
        if (answer.failure) failures.push(answer.failure)
      } catch (error) {
        failures.push(error instanceof Error ? error.message : String(error))
      }
    })).then(() => {
      if (current) setStatus({ loading: false, failure: failures[0] ?? null })
    })
    return () => {
      current = false
      clearTimeout(retry)
    }
  }, [view, search, expiredDates])

  // A pin goes when its price expires (Stay22's lifetime), and the view asks again.
  useEffect(() => {
    if (!pins.length) return
    const next = Math.min(...pins.map(pin => pin.expires))
    const timer = setTimeout(() => {
      setPins(pins => withStays(pins, []))
      setView(view => view && { ...view })
    }, Math.max(0, next - Date.now()))
    return () => clearTimeout(timer)
  }, [pins])

  // Filter before sampling: only affordable pins need native-resolution noise.
  // Remote searches keep their pool when a local filter changes, without another Stay22 call.
  const candidates = useMemo(() => expiredDates ? [] : pins.filter(pin => belowPrice(pin, maxPrice)), [pins, maxPrice, expiredDates])
  const noise = useStayNoise(candidates, zoomedIn ? view : null, metric, quietThreshold)
  const data = useMemo(() => stayFeatures(noise.pins), [noise.pins])
  const inView = view ? noise.pins.filter(pin => stayInView(pin, view)).length : 0
  const filtered = maxPrice != null || quietThreshold != null
  const note =
    view == null ? null
    : expiredDates ? 'These stay dates have passed. Choose new dates.'
    : !zoomedIn ? 'Zoom in for places to stay'
    : status.failure ? status.failure
    : inView > 0 ? null
    : noise.loading ? 'Checking noise at places to stay…'
    : status.loading ? 'Finding places to stay…'
    : noise.unavailable ? 'Noise could not be loaded. Retrying…'
    : noise.missing ? 'No matching places; some have no mapped noise'
    : filtered ? 'No places found with these filters'
    : 'No place to stay has a room here for these dates'

  return (
    <>
      {zoomedIn && (
        <Source id="stays" type="geojson" data={data}>
          <Layer
            id={DOTS}
            type="circle"
            paint={{ 'circle-radius': 4.5, 'circle-color': '#334155', 'circle-stroke-color': '#ffffff', 'circle-stroke-width': 1.5 }}
          />
          <Layer
            id={PRICES}
            type="symbol"
            filter={['!=', ['get', 'price'], '']}
            layout={{
              'text-field': ['get', 'price'],
              'text-font': [LABEL_FONT],
              'text-size': 12,
              'text-anchor': 'bottom',
              'text-offset': [0, -0.55],
              'text-padding': 1,
              'symbol-sort-key': ['-', ['get', 'reviews']],
            }}
            // Haloed as the basemap's own labels are: without glyphs nothing covers the dot.
            paint={{ 'text-color': '#0f172a', 'text-halo-color': '#ffffff', 'text-halo-width': 2 }}
          />
        </Source>
      )}
      {note && (
        <div
          data-testid="stay-note"
          role="status"
          className="pointer-events-none absolute left-1/2 top-[calc(env(safe-area-inset-top,0px)+4rem)] z-[1] -translate-x-1/2 max-w-[calc(100%-2rem)] text-center rounded-lg border border-border bg-card/95 px-3 py-1 text-xs text-muted-foreground shadow-md"
        >
          {note}
        </div>
      )}
    </>
  )
}

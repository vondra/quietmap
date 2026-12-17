// The map: basemap, noise heatmap, quiet zones, places to stay, hover readout, search flight, the
// click popup and the track of the loudest flight highlighted in it.
import { useState, useCallback, useEffect, useMemo, useRef } from 'react'
import Map, { NavigationControl, GeolocateControl, useMap, type ViewStateChangeEvent } from 'react-map-gl/maplibre'
import { setRTLTextPlugin, type GeolocateControl as GeolocateControlInstance, type StyleSpecification } from 'maplibre-gl'
// The package's exports name its ES module only; MapLibre's workers load this script file.
import rtlTextPlugin from '../../node_modules/@mapbox/mapbox-gl-rtl-text/dist/mapbox-gl-rtl-text.js?url'
import FlyToLocation from './FlyToLocation'
import WhereStandingCircle from './WhereStandingCircle'
import DetailPopup from './DetailPopup'
import FlightTrackLayer from './FlightTrackLayer'
import SegmentFanLayer from './SegmentFanLayer'
import HeatmapOverlay from './HeatmapOverlay'
import { useMediaQuery } from '../hooks/useMediaQuery'
import { HEATMAP_LAYERS, publishes, sourceOf, surroundingsOf, useTileBuild, type HeatmapSource } from '../lib/tile-urls'
import HoverTooltip from './HoverTooltip'
import AboutControl from './AboutControl'
import MapCredits from './MapCredits'
import IsochronLayer from './IsochronLayer'
import DataLayersOverlay from './DataLayersOverlay'
import StayLayer from './StayLayer'
import type { Stay, StaySearch } from '../lib/stays'
import type { DataLayerId } from '../lib/data-layers'
import MapStateSync from './MapStateSync'
import PublicOverlayOrder from './PublicOverlayOrder'
import { DEFAULT_BASEMAP, MAP_MAX_ZOOM, basemapStyle, type BasemapId } from '../utils/basemaps'
import { QUIET_THRESHOLD_DEFAULT } from '../lib/url-state'
import type { SelectedLocation } from './FlyToLocation'
import { pixelPadding, type DetailPosition, type MapCamera, type Position } from '../lib/url-state'
import type { Metric } from '../lib/hm3-decoder'
import type { SegmentFan } from '../types/noise'
import { POSITION_OPTIONS, recordHere } from '../lib/record-here'
import type { Stood } from '../lib/take-place'
import { SEARCH_FLIGHT_ZOOM } from '../lib/search-flight'
import 'maplibre-gl/dist/maplibre-gl.css'

// Arabic and Hebrew names need MapLibre's text-shaping plugin: without it the base map's style falls
// back to a name in English and shows none where OpenStreetMap has no English one. Loaded with the
// map from its own origin: left for the first such name, it never comes while every name in view
// has an English one to fall back to (Cairo stayed without its Arabic name).
// Optional: a failed load leaves Arabic and Hebrew names to their English fallback for this page rather than raising an unhandled rejection.
void setRTLTextPlugin(new URL(rtlTextPlugin, location.href).href, false).catch(() => {})

/** After a WebGL context loss MapLibre restores the pre-loss style snapshot, missing any
 *  <Source>/<Layer> added, removed or updated while the map had no style. Reloading the
 *  basemap lets react-map-gl rebuild every source and layer from current props. */
function ReloadStyleOnContextRestore({ mapStyle }: { mapStyle: StyleSpecification }) {
  const { current: mapRef } = useMap()
  useEffect(() => {
    if (!mapRef) return
    const map = mapRef.getMap()
    const reload = () => { map.setStyle(mapStyle, { diff: false }) }
    map.on('webglcontextrestored', reload)
    return () => { map.off('webglcontextrestored', reload) }
  }, [mapRef, mapStyle])
  return null
}

/** The camera's moves to where the phone stands carry the locate control's own mark: only a move of the
 *  visitor's ends the wait for the phone, and the control, when it is on, goes on following through them
 *  (under another mark it took a move at its own zoom for the visitor's and ended, the wait with it). */
const TO_WHERE_STANDING = { geolocateSource: true }
/** What the circle's ring keeps from the screen's sides (px): the page's gutter (index.css's --map-gutter). */
const RING_MARGIN_PX = 12
/** The equator's length (m), MapLibre's own figure, at 512 px a tile. */
const EQUATOR_M = 40_075_017

/** The map goes where the phone stands: to the place opened there, or, its position coarser than a
 *  street block, to the circle it may stand in, for the visitor to choose the place. Inside the map, so
 *  that a position that came before the map did is gone to as the map comes. The place's room is the
 *  phone's sheet's; the circle's, with no place open, is the screen under the search field, its zoom
 *  reckoned here: a fit adds the room the map keeps for a sheet, and on a phone on its side finds none
 *  and does nothing. */
function GoWhereStanding({ at }: { at: Position | Stood | null }) {
  const { current: map } = useMap()
  useEffect(() => {
    if (!at || !map) return
    const center: [number, number] = [at.lng, at.lat]
    if (!('accuracyM' in at)) return void map.easeTo({ center, zoom: Math.max(map.getZoom(), SEARCH_FLIGHT_ZOOM), padding: { top: 120, bottom: window.innerWidth < 768 ? 350 : 0, left: 0, right: 0 } }, TO_WHERE_STANDING)
    const room = Math.min(window.innerWidth, window.innerHeight - 120) - 2 * RING_MARGIN_PX
    const zoom = Math.log2(room * EQUATOR_M * Math.cos(at.lat * Math.PI / 180) / (512 * 2 * at.accuracyM))
    map.easeTo({ center, zoom: Math.min(zoom, SEARCH_FLIGHT_ZOOM), padding: { top: 120, bottom: 0, left: 0, right: 0 } }, TO_WHERE_STANDING)
  }, [at, map])
  return null
}

interface MapViewProps {
  isCurrentDetailPosition: (position: { lat: number; lng: number }) => boolean
  selectedLocation?: SelectedLocation | null
  view: MapCamera
  basemap?: BasemapId
  onViewChange: (view: MapCamera) => void
  onDetailPositionChange?: (pos: DetailPosition | null) => void
  detailPosition?: DetailPosition | null
  /** The outline of the building the open place answers for: its rings of [lat, lon]. */
  buildingOutline?: [number, number][][] | null
  /** What the popup highlights: a loudest flight's track or a contributor. */
  highlight?: GeoJSON.FeatureCollection | null
  /** An opened row's segments and the rays of the one selected. */
  segmentFan?: SegmentFan | null
  /** The area reachable from the open place, once drawn. */
  isochron?: GeoJSON.FeatureCollection | null
  fitIsochron?: boolean
  /** The quantity the heatmap, its hover and the quiet zones show. */
  metric?: Metric
  quietClustersEnabled?: boolean
  quietThreshold?: number
  /** The heatmap shows each place's surroundings (of every layer together) instead of its level. */
  surroundings?: boolean
  heatmapLayers?: Record<string, boolean>
  dataLayers?: DataLayerId[]
  /** The places to stay for the stay searched, when shown; a click on one selects it. */
  stays?: { search: StaySearch; maxPrice: number | null; onSelect: (stay: Stay) => void } | null
  /** Hands the parent a function that fires the map's GeolocateControl — the
   *  mobile locate box in the BasemapBar row triggers GPS through it. */
  registerGeolocateTrigger?: (trigger: () => void) => void
  /** True while the map is actively following the user's position. */
  onGeolocateActiveChange?: (active: boolean) => void
  /** True once the GeolocateControl is mounted and the browser has a
   *  geolocation API — before that a trigger tap would silently no-op. */
  onGeolocateReadyChange?: (ready: boolean) => void
}

export default function MapView({
  isCurrentDetailPosition, selectedLocation, view,
  basemap, onViewChange, onDetailPositionChange, detailPosition, buildingOutline, highlight, segmentFan, isochron, fitIsochron,
  metric = 'nden', quietClustersEnabled, quietThreshold, surroundings, heatmapLayers, dataLayers, stays,
  registerGeolocateTrigger, onGeolocateActiveChange, onGeolocateReadyChange,
}: MapViewProps) {
  const bm = basemap ?? DEFAULT_BASEMAP
  const activeQuietThreshold = quietClustersEnabled ? quietThreshold ?? QUIET_THRESHOLD_DEFAULT[metric] : null
  const denseScreen = useMediaQuery('(min-resolution: 1.5dppx), (-webkit-min-device-pixel-ratio: 1.5)')
  // A shared quiet-area cutoff needs the same finer grid on every screen.
  const tileZoomOffset = denseScreen || activeQuietThreshold !== null ? 1 : 0
  const [mapUnavailable, setMapUnavailable] = useState(false)
  const [flyToPos, setFlyToPos] = useState<DetailPosition | null>(null)
  const mapStyle = useMemo(() => basemapStyle(bm, window.location.origin), [bm])

  const handleArrived = useCallback((pos: DetailPosition) => {
    setFlyToPos(pos)
  }, [])

  // The place where the visitor stands opens at the position lib/record-here.ts takes from its one watch,
  // not at the first the locate control gets: a phone's first answers can be its Wi-Fi's, its cell's or a
  // remembered one, hundreds of metres off. Asked by the address /?record as the page starts, by the row
  // that address leaves under the search field, and by a press of the locate button, whose control draws
  // the phone's dot from a watch of its own. The visitor moving the map or opening a place before that
  // position comes cancels it.
  // The map goes to the place it opens: the control moves the camera only on its own positions, which
  // may never come (an iPhone opened the place and stayed at the country's zoom).
  const [whereStanding, setWhereStanding] = useState<Position | Stood | null>(null)
  // The control marks its own camera moves, and the page its own to where the phone stands; a resize of
  // the map's box (a phone turned) is no move of the visitor's either, and MapLibre's follow skips it the
  // same way, by the entries it carries.
  const handleMoveStart = useCallback((e: ViewStateChangeEvent & { geolocateSource?: boolean, 0?: unknown }) => {
    if (!e.geolocateSource && !(e[0] instanceof ResizeObserverEntry)) recordHere.cancel()
  }, [])
  // Not the place the page started with: an ask begun as it starts runs before this effect first does.
  const placeShown = useRef(detailPosition)
  useEffect(() => {
    if (placeShown.current === detailPosition) return
    placeShown.current = detailPosition
    recordHere.shows(detailPosition ?? null)
  }, [detailPosition])
  useEffect(() => {
    // The place opens as the very selection given: the page knows by it who opened the place.
    recordHere.opensWith(at => {
      setFlyToPos(at)
      setWhereStanding(at)
    }, setWhereStanding, placeShown.current ?? null)
    if (recordHere.standing().wish) recordHere.ask()
  }, [])

  const geolocateRef = useRef<GeolocateControlInstance | null>(null)
  useEffect(() => {
    registerGeolocateTrigger?.(() => geolocateRef.current?.trigger())
  }, [registerGeolocateTrigger])
  // Stable ref callback: an inline arrow would re-fire the control's
  // useImperativeHandle layout effect on EVERY MapView render (React appends
  // the ref itself to the deps), cascading an extra render of the whole map
  // tree per unrelated state change.
  const setGeolocateRef = useCallback((instance: GeolocateControlInstance | null) => {
    geolocateRef.current = instance
    onGeolocateReadyChange?.(instance !== null && 'geolocation' in navigator)
  }, [onGeolocateReadyChange])

  const tileBuild = useTileBuild()
  // The layers on, as one source in the chosen quantity: every layer the painted total, one its own
  // tiles, several their combination (`hm3-combine`). A layer the manifest does not publish (no
  // archive painted yet) has no tiles to fetch, nor has Lden before squares are painted with it.
  const heatmapSource = useMemo((): HeatmapSource | null => {
    if (tileBuild !== null && !publishes(tileBuild, metric)) return null
    if (surroundings) return surroundingsOf(metric)
    const active = HEATMAP_LAYERS.filter(s => !!heatmapLayers?.[s])
    if (active.length === HEATMAP_LAYERS.length) return sourceOf(active, metric)
    return sourceOf(active.filter(s => tileBuild === null || s in tileBuild.byLayer), metric)
  }, [heatmapLayers, tileBuild, metric, surroundings])

  const map = (
    <Map
      initialViewState={{
        latitude: view.lat,
        longitude: view.lng,
        zoom: view.zoom,
        bearing: view.bearing,
        pitch: view.pitch,
        padding: pixelPadding(view.padding, window.innerWidth, window.innerHeight),
      }}
      style={{ width: '100%', height: '100%' }}
      mapStyle={mapStyle}
      onMoveStart={handleMoveStart}
      onError={event => {
        // A failed map constructor has no target. Errors from individual tiles have a live map.
        if (!event.target) setMapUnavailable(true)
        console.error(event.error)
      }}
      fadeDuration={0}
      maxZoom={MAP_MAX_ZOOM}
      attributionControl={false}
      // Defaults (deceleration 2500, maxSpeed 1400) give ~1.25 s inertia on a medium
      // flick — too sluggish. 4000 / 1100 lands around ~780 ms, between the default
      // and a Google-Maps-snappy feel.
      dragPan={{ deceleration: 4000, maxSpeed: 1100 }}
    >
      <NavigationControl position="bottom-left" showCompass={false} />
      <MapCredits folds={bm === 'standard'} />
      <AboutControl />
      {/* Precise location is user-triggered (Google pattern): the initial view
          only approximates from browser language (utils/initial-view.ts); GPS
          fires on this button's click, when the permission prompt is expected. */}
      {/* trackUserLocation is what makes the button STATEFUL (blue while
          following, outline when the map pans away) — without it maplibre
          never applies the -active class at all. */}
      <GeolocateControl
        ref={setGeolocateRef}
        position="bottom-left"
        trackUserLocation
        showUserLocation
        positionOptions={POSITION_OPTIONS}
        fitBoundsOptions={{ maxZoom: 14 }}
        onTrackUserLocationStart={() => {
          recordHere.ask()
          onGeolocateActiveChange?.(true)
        }}
        // Fires for BACKGROUND (user panned away while tracking) as well as
        // OFF. The row's icon deliberately shows blue only while actively
        // FOLLOWING — distinguishing the two would need maplibre's private
        // _watchState, and the location dot stays visible either way.
        onTrackUserLocationEnd={() => {
          recordHere.cancel()
          onGeolocateActiveChange?.(false)
        }}
        // PERMISSION_DENIED goes straight to OFF without a
        // trackuserlocationend — without this the row's icon stays blue. The page's own watch hears the
        // refusal itself; a position not found yet keeps the control's watch, and the page's waits it out.
        onError={() => onGeolocateActiveChange?.(false)}
      />
      {/* Noise and quiet zones share the map's context below data layers and labels. */}
      <HeatmapOverlay source={heatmapSource} metric={metric} zoomOffset={tileZoomOffset}
        quietThreshold={activeQuietThreshold} />
      <DataLayersOverlay layers={dataLayers ?? []} />
      <FlyToLocation location={selectedLocation ?? null} onArrived={handleArrived} />
      <GoWhereStanding at={whereStanding} />
      <WhereStandingCircle />
      <HoverTooltip source={heatmapSource} zoomOffset={tileZoomOffset} />
      <DetailPopup
        isCurrentDetailPosition={isCurrentDetailPosition}
        detailPosition={detailPosition ?? null}
        buildingOutline={buildingOutline ?? null}
        triggerPosition={flyToPos}
        onDetailPositionChange={onDetailPositionChange}
        onStaySelect={stays?.onSelect}
      />
      {/* A new search starts from no pins. */}
      {stays && <StayLayer key={JSON.stringify(stays.search)} search={stays.search} maxPrice={stays.maxPrice}
        metric={metric} quietThreshold={activeQuietThreshold} />}
      {/* The segments above the opened row's highlight: a style rebuild adds the layers in this
          order. */}
      <IsochronLayer area={isochron ?? null} fit={fitIsochron ?? false} />
      <FlightTrackLayer highlight={highlight ?? null} />
      <SegmentFanLayer fan={segmentFan ?? null} />
      <PublicOverlayOrder />
      <ReloadStyleOnContextRestore mapStyle={mapStyle} />
      <MapStateSync view={view} onViewChange={onViewChange} />
    </Map>
  )
  return (
    <>
      {map}
      <p role="status" aria-atomic="true" className="pointer-events-none absolute inset-x-0 top-[calc((100%_-_var(--sheet-height,0px))/2)] -translate-y-1/2 px-4 text-center text-sm text-muted-foreground md:right-[calc(var(--map-card-column)+var(--map-gutter))] md:top-1/2">
        {mapUnavailable && 'The map could not be displayed in this browser.'}
      </p>
    </>
  )
}

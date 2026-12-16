// The map application: search, layer controls, the map, and the popup card or sheet, with every
// piece of state mirrored into the shareable URL hash.
import { useState, useCallback, useRef, useEffect, useLayoutEffect, useMemo } from 'react'
import MapView from './components/MapView'
import SearchBar from './components/SearchBar'
import ControlCard from './components/ControlCard'
import IsochronPanel from './components/IsochronPanel'
import { ICON_BUTTON } from './components/ui/button'
import DetailCard from './components/DetailCard'
import LayersPanel from './components/LayersPanel'
import MobileDetailSheet from './components/MobileDetailSheet'
import BasemapBar from './components/BasemapBar'
import { useUrlState } from './hooks/useUrlState'
import { QUIET_THRESHOLD_DEFAULT, sameDetailPosition } from './lib/url-state'
import { streamPopup } from './lib/popup-stream'
import type { Metric } from './lib/hm3-decoder'
import type { SelectedLocation } from './components/FlyToLocation'
import { ADDRESS_FLIGHT_ZOOM, SEARCH_FLIGHT_ZOOM } from './lib/search-flight'
import type { PopupUpdate, SegmentFan } from './types/noise'
import { contributorHighlight, highlightGeoJson, topFlightKey } from './components/noise/top-flights'
import { type BasemapId } from './utils/basemaps'
import { setDocumentTitle } from './utils/page-title'
import AccountButton from './components/AccountButton'
import PlaceMedia, { MediaButtons } from './components/PlaceMedia'
import RecordHere from './components/RecordHere'
import { entryOpeningAt, historyPoint, levelsAt, nearestPlace, samePlace, titleAt } from './lib/place-rules'
import { usePlaces } from './hooks/usePlaces'
import { createMediaKeeper } from './lib/media-keeper'
import { isSignedIn } from './lib/places-keeper'
import { startRecording } from './lib/recorder'
import { awaitedCode, forgetAwaitedCode } from './lib/sign-in-code'
import { DESKTOP_QUERY, useIsDesktop } from './hooks/useIsDesktop'
import { useSourceOutline } from './hooks/useSourceOutline'
import type { DataLayerId } from './lib/data-layers'
import { firstCheckin, type Stay, type StaySearch } from './lib/stays'

import { PopupStateContext } from './hooks/usePopupState'
import { useReachableArea } from './hooks/useReachableArea'
import { useSelectedStay } from './hooks/useSelectedStay'
import type { DetailPosition, MapCamera, Position, ReachOptions, ReachRequest } from './lib/url-state'

export default function App() {
  const { state, updateUrl } = useUrlState()
  const { detailPosition, metric, quietThreshold, basemap, heatmapLayers, dataLayers,
    stays: staysOn, quietClusters: quietClustersEnabled, surroundings, staySearch, stayMaxPrice,
    controls: cardTab, calculation: calculationOpen, isochronOpen } = state
  const layersOpen = cardTab === 'layers'
  const setCardTab = (controls: typeof cardTab) => updateUrl({ controls })
  const setAccountOpen = (open: boolean) => updateUrl({ controls: open ? 'account' : null })
  const setLayersOpen = (open: boolean) => updateUrl({ controls: open ? 'layers' : null })
  const toggleCalculation = () => updateUrl(s => ({ calculation: !s.calculation }))
  const [staySeed, setStaySeed] = useState<{ stay: Stay; search: StaySearch } | null>(null)
  const { stay: selectedStay, message: stayMessage } = useSelectedStay(state.stayId, detailPosition, staySearch, staySeed)
  const isochron = useReachableArea(state.reach)
  const showIsochron = (reach: ReachRequest) => {
    if (!state.reach) isochron.fitNext.current = true
    isochron.retry()
    updateUrl({ reach, reachOptions: { minutes: reach.minutes, mode: reach.mode } })
  }
  const changeIsochron = (reachOptions: ReachOptions) => updateUrl(s => ({
    reachOptions,
    ...(s.reach && reachOptions.minutes >= 1 ? { reach: { lat: s.reach.lat, lng: s.reach.lng, ...reachOptions } } : {}),
  }))
  const clearIsochron = () => updateUrl({ reach: null })
  const latestState = useRef(state)
  latestState.current = state

  const [selectedLocation, setSelectedLocation] = useState<SelectedLocation | null>(null)
  // A search's result on its way: its name, for the history when its popup opens there.
  const searchedName = useRef<{ at: { lat: number; lng: number }; name: string } | null>(null)
  const activeDetailPosition = useRef(detailPosition)
  activeDetailPosition.current = detailPosition
  const isCurrentDetailPosition = useCallback((position: { lat: number; lng: number }) =>
    activeDetailPosition.current === position, [])
  // The latest streamed update of the open point (each replaces the previous one); the card opens
  // with a skeleton at the click and keeps the position on an error, so the visitor sees where.
  const [noiseAnswer, setNoiseAnswer] = useState<{ position: Position; data?: PopupUpdate; error?: string }>()
  const currentAnswer = noiseAnswer?.position === detailPosition ? noiseAnswer : undefined
  const noiseDetailData = currentAnswer?.data ?? null
  const noiseDetailError = currentAnswer?.error ?? null
  // What the map highlights: a loudest flight's track (its row hovered, or tapped on a phone), by
  // key, or a contributor's lines (its row opened), by `source:<id>`; read from the latest
  // update, so it follows the stream and goes when it leaves the list.
  const highlighted = typeof state.popup.highlight === 'string' ? state.popup.highlight : null
  const setHighlighted = (key: string | null) => updateUrl(s => {
    const popup = { ...s.popup }; delete popup.highlight
    if (key) popup.highlight = key
    return { popup }
  })
  // An opened row's segments and rays on the map, while its segments are open: the row that drew
  // them last; closing another row's leaves them.
  const [fan, setFan] = useState<SegmentFan | null>(null)
  const showFan = useCallback((source: string, next: SegmentFan | null) =>
    setFan(current => next ?? (current?.source === source ? null : current)), [])
  const desktop = useIsDesktop()
  // The history of places opened, in its order, and the names given places: this browser's, or the
  // signed-in visitor's account's.
  const {
    account, sessionKnown, recent: recentPlaces, titles: placeTitles, notSaved, open: countOpening, answered, nameLate, forget: forgetPlace,
    rename, signOut, deleteAccount, confirmSignIn,
  } = usePlaces()
  const accountPanel = { account, onSignOut: signOut, onDeleteAccount: deleteAccount, onSignedIn: confirmSignIn }
  // Signed in, by the link or the code, no code is awaited any more, so a later sign-out shows none; signed
  // out with one awaited, as when a phone's app was reloaded while its visitor read the mail, the page
  // opens on the code's field.
  useEffect(() => {
    if (isSignedIn(account)) forgetAwaitedCode()
    else if (account === null && awaitedCode()) updateUrl({ controls: 'account' })
  }, [account, updateUrl])
  const highlightedSource = highlighted?.startsWith('source:')
    ? noiseDetailData?.top_contributors.find(c => `source:${c.id}` === highlighted)
    : undefined
  const highlightedTrack = noiseDetailData?.top_flights.find(f => topFlightKey(f) === highlighted)?.track
  const outlineId = highlightedSource?.source_type === 'industrial'
    && highlightedSource.metadata?.source_type !== 'wind_turbine'
    ? highlightedSource.id
    : null
  const sourceOutline = useSourceOutline(outlineId)
  const highlight = sourceOutline ?? (highlightedSource?.geometry
    ? contributorHighlight(highlightedSource)
    : highlightedTrack ? highlightGeoJson(highlightedTrack) : null)
  // Mobile locate box lives in the BasemapBar row (one container = one
  // baseline); it fires the map's GeolocateControl through this ref.
  const geolocateTrigger = useRef<() => void>(() => {})
  const [geolocateActive, setGeolocateActive] = useState(false)
  const [geolocateReady, setGeolocateReady] = useState(false)
  const registerGeolocateTrigger = useCallback((trigger: () => void) => {
    geolocateTrigger.current = trigger
  }, [])
  const handleLocate = useCallback(() => geolocateTrigger.current(), [])
  // What the address /?record leaves under the search field asks the phone where it stands through this.
  const askWhereStanding = useRef<() => void>(() => {})
  const registerAskWhereStanding = useCallback((ask: () => void) => {
    askWhereStanding.current = ask
  }, [])
  const handleAskWhereStanding = useCallback(() => askWhereStanding.current(), [])
  const getMapView = useCallback(() => latestState.current, [])

  // A shared address already identifies the receiver, even before the map can draw.
  // Download the card while the server computes. Changing or closing the point cancels its request.
  useEffect(() => {
    if (!detailPosition) return
    void import('./components/NoiseDetailContent')
    const controller = new AbortController()
    void streamPopup(detailPosition, controller.signal, {
      onUpdate: data => { if (isCurrentDetailPosition(detailPosition)) setNoiseAnswer({ position: detailPosition, data }) },
      onError: error => { if (isCurrentDetailPosition(detailPosition)) setNoiseAnswer({ position: detailPosition, error }) },
    })
    return () => controller.abort()
  }, [detailPosition, isCurrentDetailPosition])

  // Tab/share title tracks the open popup: reverse-geocode the position
  // (place-level, server-cached) and compose "Camden, London - 62 dB -
  // quietmap.org" — place first, never the number. The lookup is not cancelled
  // by the next click: a name that comes back late still names its recent tab. The name is kept
  // with the point it is for, so a moved popup never shows the previous place, not for a frame.
  const [geocoded, setGeocoded] = useState<{ lat: number, lng: number, place: string } | null>(null)
  const detailPlaceName = geocoded && detailPosition
    && geocoded.lat === detailPosition.lat && geocoded.lng === detailPosition.lng ? geocoded.place : null
  useEffect(() => {
    if (!detailPosition) return
    const position = detailPosition
    let open = true
    fetch(`/api/reverse?lat=${position.lat}&lon=${position.lng}`)
      .then(res => (res.ok ? res.json() : null))
      .then(json => {
        const place = typeof json?.place === 'string' && json.place ? json.place : null
        if (!place) return
        if (open) setGeocoded({ lat: position.lat, lng: position.lng, place })
        nameLate(position, place)
      })
      .catch(() => {})
    return () => { open = false }
  }, [detailPosition, nameLate])

  const openEntry = detailPosition ? entryOpeningAt(recentPlaces, placeTitles, detailPosition) : undefined
  const openRowLat = openEntry?.lat
  const openRowLng = openEntry?.lng
  const completeAnswer = useMemo(() => detailPosition && noiseDetailData && !noiseDetailData.partial ? {
    ...detailPosition, place: detailPlaceName,
    sone: noiseDetailData.loudness?.nden_sone ?? null, lden: noiseDetailData.total_lden,
  } : null, [detailPosition, noiseDetailData, detailPlaceName])
  // Sign-in can transfer this exact destination to another history row. A refresh of the same row cannot retry a failed save.
  // The history keeps a point's levels: an address's answer is its building's, which its row, reopened at
  // the point, does not ask again, so it is shown and not kept, and a point's kept levels are not shown for it.
  useEffect(() => {
    if (completeAnswer && !completeAnswer.address && openRowLat != null && openRowLng != null) answered(completeAnswer)
  }, [completeAnswer, openRowLat, openRowLng, answered])
  // The open place's own name, given or taken back under the search field, and its entry of the history,
  // which knows its name before the geocoder answers (a search's result, a place opened before).
  const detailTitle = detailPosition ? titleAt(placeTitles, detailPosition, recentPlaces)?.title ?? null : null
  const openLevels = completeAnswer ?? (detailPosition && !detailPosition.address ? levelsAt(openEntry, detailPosition) : null)
  // Every opened point joins the history, including pasted addresses and browser Back.
  useEffect(() => {
    const searched = searchedName.current
    searchedName.current = null
    if (detailPosition) countOpening(detailPosition, searched && samePlace(searched.at, detailPosition) ? searched.name : null)
  }, [detailPosition, countOpening])
  // The visitor's recordings and photos of the open place, nothing sent before the session is known.
  const [media] = useState(() => createMediaKeeper(startRecording))
  useEffect(() => media.open(!sessionKnown ? undefined : isSignedIn(account) ? account.email : null, detailPosition), [media, account, sessionKnown, detailPosition])
  // The keeper outlives the page's components: a take still running when the page fails to draw
  // (AppErrorBoundary) ends then, and its write into the browser starts before the message is drawn
  // (a layout effect's cleanup runs within the commit), so the message's Reload waits for it.
  useLayoutEffect(() => () => media.stopRecording(), [media])

  const detailTotalLden = noiseDetailData?.total_lden ?? null
  useEffect(() => {
    setDocumentTitle(detailPosition
      ? [detailTitle ?? detailPlaceName, detailTotalLden != null ? `${Math.round(detailTotalLden)} dB` : null]
      : [])
  }, [detailPosition, detailTitle, detailPlaceName, detailTotalLden])

  const handleHeatmapLayersChange = (heatmapLayers: Record<string, boolean>) => updateUrl({ heatmapLayers })
  const handleDataLayersChange = (dataLayers: DataLayerId[]) => updateUrl({ dataLayers })
  const handleStaysChange = (stays: boolean) => { setStaySeed(null); updateUrl({ stays, stayId: null }) }
  const handleStaySearchChange = useCallback((staySearch: StaySearch) => {
    setStaySeed(null)
    updateUrl({ staySearch, stayId: null })
  }, [updateUrl])
  useEffect(() => {
    let day = firstCheckin()
    const roll = () => {
      const today = firstCheckin()
      if (today === day) return
      day = today
      if (latestState.current.staySearch.checkin >= today) return
      setStaySeed(null)
      // A passed date remains the selected date, with no old price or silent date substitution.
      updateUrl(s => ({ staySearch: { ...s.staySearch } }))
    }
    const minute = setInterval(roll, 60_000)
    document.addEventListener('visibilitychange', roll)
    return () => { clearInterval(minute); document.removeEventListener('visibilitychange', roll) }
  }, [updateUrl])
  const handleViewChange = useCallback((view: MapCamera) => updateUrl(view), [updateUrl])
  const handleQuietClustersChange = (quietClusters: boolean) => updateUrl({ quietClusters })
  const handleSurroundingsChange = (surroundings: boolean) => updateUrl({ surroundings })
  const handleQuietThresholdChange = (quietThreshold: number) => updateUrl({ quietThreshold })
  const handleMetricChange = (metric: Metric) => updateUrl(s => s.metric === metric ? {} : { metric, quietThreshold: QUIET_THRESHOLD_DEFAULT[metric] })

  // A different point discards its answer and map overlays, including when a pasted link changes it.
  useEffect(() => {
    setFan(null)
  }, [detailPosition])
  const handleDetailPositionChange = useCallback((pos: DetailPosition | null) => {
    activeDetailPosition.current = pos
    setStaySeed(null)
    updateUrl(s => ({ detailPosition: pos, stayId: null, popup: {}, scroll: { ...s.scroll, detail: 0 }, controls: pos ? (s.detailPosition ? s.controls : null) : window.matchMedia(DESKTOP_QUERY).matches ? 'layers' : null,
      sheetExpanded: true, ...(pos ? {} : { calculation: false }) }))
  }, [updateUrl])
  const handleStaySelect = useCallback((stay: Stay) => {
    handleDetailPositionChange({ lat: stay.lat, lng: stay.lng })
    setStaySeed({ stay, search: latestState.current.staySearch })
    updateUrl({ stayId: stay.id })
  }, [handleDetailPositionChange, updateUrl])
  const stays = useMemo(() => (staysOn ? { search: staySearch, maxPrice: stayMaxPrice, onSelect: handleStaySelect } : null),
    [staysOn, staySearch, stayMaxPrice, handleStaySelect])

  const handleNoiseClose = useCallback(() => {
    handleDetailPositionChange(null)
  }, [handleDetailPositionChange])

  const handleBasemapChange = (basemap: BasemapId) => updateUrl({ basemap })
  // The reachable area: its button at the search field's end, where dev1 had it, and its panel
  // below the open place's row (or directly under the search field once the place is closed).
  const isochronButton = (
    <button
      type="button"
      aria-label="Reachable area"
      aria-expanded={isochronOpen}
      title="The area reachable from here"
      className={`${ICON_BUTTON} aria-expanded:bg-accent aria-expanded:text-foreground`}
      onClick={() => updateUrl(s => ({ isochronOpen: !s.isochronOpen }))}
    >
      {/* The place and the rings reached from it (dev1's). */}
      <svg viewBox="0 0 24 24" className="size-5" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden>
        <circle cx="12" cy="12" r="2.5" />
        <circle cx="12" cy="12" r="6.5" strokeDasharray="4 3" />
        <circle cx="12" cy="12" r="10.5" strokeDasharray="4 5" />
      </svg>
    </button>
  )
  // Folded, the panel keeps what it holds: its minutes, a request on its way, what went wrong.
  const reachName = state.reach && (titleAt(placeTitles, state.reach, recentPlaces)?.title
    ?? (sameDetailPosition(state.reach, detailPosition) ? detailPlaceName : null)
    ?? nearestPlace(recentPlaces, state.reach)?.place
    ?? `${state.reach.lat.toFixed(4)}, ${state.reach.lng.toFixed(4)}`)
  const isochronOrigin = detailPosition ?? state.reach
  const isochronPanel = isochronOrigin && (
    <div hidden={!isochronOpen}>
      <IsochronPanel
        at={isochronOrigin}
        from={reachName}
        atOtherPlace={Boolean(state.reach && detailPosition && !sameDetailPosition(state.reach, detailPosition))}
        options={state.reach ? { minutes: state.reach.minutes, mode: state.reach.mode } : state.reachOptions}
        onChange={changeIsochron}
        onShow={showIsochron}
        busy={isochron.busy}
        error={isochron.error}
      />
    </div>
  )
  const stayControls = { staysOn, onStaysChange: handleStaysChange, staySearch, onStaySearchChange: handleStaySearchChange,
    stayMaxPrice, onStayMaxPriceChange: (stayMaxPrice: number | null) => updateUrl({ stayMaxPrice }),
    reachLabel: state.reach ? `${state.reach.minutes} min from ${reachName}` : null, onClearReach: clearIsochron,
    advanced: state.advanced, onAdvancedChange: (advanced: boolean) => updateUrl({ advanced }) }

  return (
    // The app is the box the fixed controls stand in: a phone browser's 100vh reaches under its
    // toolbar, which put the map's own corner controls (the ⓘ) below the control row.
    <PopupStateContext.Provider value={{ popup: state.popup, scroll: state.scroll, update: updateUrl }}>
    <div className="fixed inset-0 overflow-hidden">
      <SearchBar
        metric={metric}
        onSelect={(at, name) => {
          searchedName.current = name ? { at, name } : null
          setSelectedLocation({ lat: at.lat, lon: at.lng, ...(at.address
            ? { zoom: ADDRESS_FLIGHT_ZOOM, address: true }
            : { zoom: SEARCH_FLIGHT_ZOOM }) })
        }}
        getMapView={getMapView}
        history={recentPlaces}
        titles={placeTitles}
        open={detailPosition && {
          at: detailPosition,
          place: openEntry?.place ?? detailPlaceName,
          sone: openLevels?.sone ?? null,
          lden: openLevels?.lden ?? null,
        }}
        notSaved={notSaved}
        // A place of the history flies in as a search's result does, out, across and in, to at least the
        // search's zoom, and opens on arrival. A named place opens at the point it was named at, not where
        // its entry was first opened up to 30 m away (owner 2026-10-30: a house named, reopened 20 m
        // across the street; the history's move kept the zoom, far out, without the way across).
        onOpenPlace={place => {
          countOpening(place)
          const at = historyPoint(recentPlaces, placeTitles, place)
          setSelectedLocation({ lat: at.lat, lon: at.lng, zoom: Math.max(latestState.current.zoom, SEARCH_FLIGHT_ZOOM) })
        }}
        onRename={rename}
        onForget={forgetPlace}
        onSignIn={account === null ? () => setCardTab('account') : undefined}
        // The microphone and the camera where a visitor records, on a touch screen, by the place's name;
        // under the row the take while it runs, and the place's recordings and photos. Made anew
        // for each place and account under its key (what was open belongs to them): siblings under one
        // key once left a name field behind.
        openAction={<MediaButtons media={media} />}
        fieldAction={isochronOrigin ? isochronButton : undefined}
        accountAction={<AccountButton {...accountPanel} open={cardTab === 'account' && !desktop} onOpenChange={setAccountOpen} />}
      >
        {isochronPanel}
        {detailPosition && <PlaceMedia key={`${isSignedIn(account) ? account.email : ''}@${detailPosition.lat},${detailPosition.lng}`} media={media} onSignIn={() => setAccountOpen(true)} />}
        <RecordHere onAsk={handleAskWhereStanding} />
      </SearchBar>

      {/* UI overlays */}
      <div className="absolute inset-0 z-[1002] pointer-events-none">
        {/* The layers card and the detail card are shrinkable flex items (min-h-0)
            that scroll their own content, so on a short viewport both stay reachable. The column ends
            8 px over the map's corner row (10 px from the bottom, as high as its ⓘ or its credit wrapped
            on a narrow screen), whose credits and ⓘ stay in sight with every card open. */}
        <div className="map-card-column hidden md:flex absolute top-3 right-(--map-gutter) bottom-[max(44px,calc(var(--map-footer-height,0px)+18px))] flex-col gap-2 w-(--map-card-column) overflow-hidden">
          <ControlCard
            tab={desktop ? cardTab : null}
            onTabChange={setCardTab}
            {...accountPanel}
            surroundings={surroundings}
            onSurroundingsChange={handleSurroundingsChange}
            quietClustersEnabled={quietClustersEnabled}
            onQuietClustersChange={handleQuietClustersChange}
            metric={metric}
            onMetricChange={handleMetricChange}
            quietThreshold={quietThreshold}
            onQuietThresholdChange={handleQuietThresholdChange}
            heatmapLayers={heatmapLayers}
            onHeatmapLayersChange={handleHeatmapLayersChange}
            dataLayers={dataLayers}
            onDataLayersChange={handleDataLayersChange}
            {...stayControls}
          />
          <DetailCard
            metric={metric}
            noiseData={noiseDetailData}
            position={detailPosition}
            error={noiseDetailError}
            onNoiseClose={handleNoiseClose}
            onHighlight={setHighlighted}
            calculationOpen={calculationOpen && desktop}
            onCalculationToggle={toggleCalculation}
            onFan={showFan}
            stay={selectedStay}
            stayMessage={stayMessage}
          />
        </div>

        <div className="pointer-events-auto">
          <BasemapBar
            basemap={basemap}
            onBasemapChange={handleBasemapChange}
            onLocate={handleLocate}
            locating={geolocateActive}
            locateReady={geolocateReady}
          />
        </div>
      </div>

      <MapView
        isCurrentDetailPosition={isCurrentDetailPosition}
        selectedLocation={selectedLocation}
        view={state}
        basemap={basemap}
        onViewChange={handleViewChange}
        onDetailPositionChange={handleDetailPositionChange}
        detailPosition={detailPosition}
        buildingOutline={noiseDetailData?.building?.outline ?? null}
        highlight={highlight}
        segmentFan={fan}
        isochron={isochron.area}
        fitIsochron={isochron.fit}
        quietClustersEnabled={quietClustersEnabled}
        surroundings={surroundings}
        metric={metric}
        quietThreshold={quietThreshold}
        heatmapLayers={heatmapLayers}
        dataLayers={dataLayers}
        stays={stays}
        registerGeolocateTrigger={registerGeolocateTrigger}
        registerAskWhereStanding={registerAskWhereStanding}
        onGeolocateActiveChange={setGeolocateActive}
        onGeolocateReadyChange={setGeolocateReady}
      />

      {/* Mobile: layers toggle button */}
      {!layersOpen && (
        <button
          onClick={() => { handleNoiseClose(); setLayersOpen(true) }}
          className="fixed bottom-[calc(16px+var(--map-footer-height))] right-[10px] z-[1003] flex h-11 w-11 items-center justify-center rounded-lg bg-background md:hidden"
          style={{ boxShadow: '0 0 0 2px rgba(0,0,0,.1)' }}
          aria-label="Toggle layers panel"
        >
          <svg xmlns="http://www.w3.org/2000/svg" className="h-4 w-4 text-muted-foreground" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
            <polygon points="12 2 2 7 12 12 22 7 12 2" />
            <polyline points="2 17 12 22 22 17" />
            <polyline points="2 12 12 17 22 12" />
          </svg>
        </button>
      )}

      {/* Mobile: layers panel (bottom sheet) */}
      <div className="md:hidden">
        <LayersPanel
          open={layersOpen && !desktop}
          onClose={() => setLayersOpen(false)}
          surroundings={surroundings}
          onSurroundingsChange={handleSurroundingsChange}
          quietClustersEnabled={quietClustersEnabled}
          onQuietClustersChange={handleQuietClustersChange}
          metric={metric}
          onMetricChange={handleMetricChange}
          quietThreshold={quietThreshold}
          onQuietThresholdChange={handleQuietThresholdChange}
          heatmapLayers={heatmapLayers}
          onHeatmapLayersChange={handleHeatmapLayersChange}
          dataLayers={dataLayers}
          onDataLayersChange={handleDataLayersChange}
          {...stayControls}
        />
      </div>

      {/* Mobile: detail sheet */}
      <MobileDetailSheet
        metric={metric}
        data={noiseDetailData}
        expanded={state.sheetExpanded}
        onExpandedChange={sheetExpanded => updateUrl({ sheetExpanded })}
        position={detailPosition}
        error={noiseDetailError}
        onClose={handleNoiseClose}
        onHighlight={setHighlighted}
        calculationOpen={calculationOpen && !desktop}
        onCalculationToggle={toggleCalculation}
        onFan={showFan}
        stay={selectedStay}
        stayMessage={stayMessage}
      />

    </div>
    </PopupStateContext.Provider>
  )
}

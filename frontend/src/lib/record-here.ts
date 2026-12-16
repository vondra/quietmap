// Where the phone stands, and the place the map opens there: for /?record, the address a task's link and
// the map on a phone's home screen open (public/manifest.webmanifest), which asks the phone as the page
// starts; for the locate button; and for a take, filed where the phone stood once it walked on from the
// place its position had opened. A query, not a fragment: opened while the map is open, it loads the page
// again, where a fragment would only move the open page's address.
import { parseDetailPosition, type Position } from './url-state.ts'
import { SAME_PLACE_M, metresBetween, samePlace } from './place-rules.ts'

/** How long the phone is given, from its first answer, to find its position to within SAME_PLACE_M: a
 *  phone's GPS fixes outdoors within seconds once on, its first fixes from Wi-Fi or the cell coarser. */
const POSITION_WAIT_MS = 20_000
/** How the map asks the phone where it stands: by its GPS and afresh, as without them a phone may answer
 *  from Wi-Fi, the cell or its memory, hundreds of metres off. */
export const POSITION_OPTIONS: PositionOptions = { enableHighAccuracy: true, maximumAge: 0 }
/** A position coarser than SAME_PLACE_M still tells where the visitor stands when it is within this:
 *  indoors and between houses a phone fixes to 30 or 40 m and gets no better; beyond a street block the
 *  place opened would be another street's. */
const COARSE_POSITION_M = 100

/** Where the phone stood, with its own accuracy (m). */
export interface Stood extends Position { accuracyM: number }

/** Where the visitor stands; or that the browser does not tell; or the best the phone gave, coarser than
 *  a street block (null: nothing). */
type Found = { at: Stood } | { refused: true } | { coarse: Stood | null }

const stoodAt = (coords: GeolocationCoordinates): Stood => ({ lat: coords.latitude, lng: coords.longitude, accuracyM: Math.round(coords.accuracy) })

/** The phone's position, the only one the map opens a place at: at once when it is known to within
 *  SAME_PLACE_M, the distance within which the map keeps a place's recordings together; else the best it
 *  gave in POSITION_WAIT_MS when that is within COARSE_POSITION_M. The wait counts from the phone's first
 *  answer, a position or that it has none yet: the browser's question whether the map may know the
 *  position takes the visitor's own time, and some browsers count theirs through it. Aborted, it stops
 *  asking the phone. */
function findPosition(signal: AbortSignal): Promise<Found> {
  if (!('geolocation' in navigator)) return Promise.resolve({ refused: true })
  return new Promise(resolve => {
    let best: GeolocationCoordinates | null = null
    let timer: ReturnType<typeof setTimeout> | undefined
    const finish = (answer: Found) => {
      navigator.geolocation.clearWatch(watch)
      clearTimeout(timer)
      if ('at' in answer) phoneTold = true
      resolve(answer)
    }
    const answered = () => {
      timer ??= setTimeout(() => finish(best && best.accuracy <= COARSE_POSITION_M ? { at: stoodAt(best) } : { coarse: best && stoodAt(best) }), POSITION_WAIT_MS)
    }
    const watch = navigator.geolocation.watchPosition(({ coords }) => {
      if (coords.accuracy <= SAME_PLACE_M) return finish({ at: stoodAt(coords) })
      if (!best || coords.accuracy < best.accuracy) best = coords
      answered()
    }, error => {
      if (error.code === error.PERMISSION_DENIED) finish({ refused: true })
      else answered()
    }, { ...POSITION_OPTIONS, timeout: POSITION_WAIT_MS })
    signal.addEventListener('abort', () => finish({ coarse: null }), { once: true })
  })
}

/** Whether the phone told this page where it stands: asked again, it asks the visitor nothing. */
let phoneTold = false

/** Watches where the phone stands while a take records: a visitor who walked on from the place the map
 *  opened records elsewhere, and the take alone would not tell. Only a phone that told this page before
 *  is asked, so the visitor is asked nothing. The function returned ends the watch and gives the most
 *  accurate position it got within COARSE_POSITION_M, of equals the last, or null. */
export function standingDuringATake(): () => Stood | null {
  if (!phoneTold) return () => null
  let best: GeolocationCoordinates | null = null
  const watch = navigator.geolocation.watchPosition(({ coords }) => {
    if (coords.accuracy <= Math.min(COARSE_POSITION_M, best?.accuracy ?? Infinity)) best = coords
  }, () => {}, POSITION_OPTIONS)
  return () => {
    navigator.geolocation.clearWatch(watch)
    return best && stoodAt(best)
  }
}

/** What /?record still asks of the page, drawn under the search field until a place is open
 *  (components/RecordHere.tsx): the phone is being asked where it stands; a tap may ask it, again; the
 *  browser does not tell. Null without the wish: another address, a desktop, or a place is open. */
export type Wish = 'asking' | 'ask' | 'refused'

/** The word leaves the address once a place is open, which a reload or a copied link then opens; until
 *  then it stays, so that the page opened in another browser asks there. */
function forgetTheWord() {
  const query = new URLSearchParams(window.location.search)
  if (!query.has('record')) return
  query.delete('record')
  const rest = query.toString()
  window.history.replaceState(window.history.state, '', `${window.location.pathname}${rest ? `?${rest}` : ''}${window.location.hash}`)
}

/** Read as the page starts: on a touch screen, where a visitor stands at the place and the microphone
 *  is; a place the address names is the one it opens. */
let wish: Wish | null = new URLSearchParams(window.location.search).has('record')
  && window.matchMedia('(pointer: coarse)').matches
  && parseDetailPosition(new URLSearchParams(window.location.hash.slice(1)).get('d')) === null ? 'ask' : null
if (!wish) forgetTheWord()
const listeners = new Set<() => void>()
function wishes(next: Wish | null) {
  if (wish === null || wish === next) return
  wish = next
  if (!wish) forgetTheWord()
  listeners.forEach(listener => listener())
}

export const recordHere = {
  wish: () => wish,
  subscribe(listener: () => void) {
    listeners.add(listener)
    return () => { listeners.delete(listener) }
  },
}

/** The search for the phone on its way, and how the map opens a place (MapView's, kept from the last
 *  search for a take that follows the phone). */
let searching: AbortController | null = null
let openPlace: ((at: Position) => void) | null = null
/** The place the phone's position opened, while it is the one open: a take there follows the phone. */
let placeWhereStood: Position | null = null

/** Asks the phone where it stands and opens the place there with `open`; a position coarser than a
 *  street block opens none and is given to `near`, for the map to go there and the visitor to choose.
 *  One search at a time: asked again, the earlier one ends. */
export function openWhereStanding(open: (at: Position) => void, near: (at: Stood) => void) {
  searching?.abort()
  const search = searching = new AbortController()
  openPlace = open
  wishes('asking')
  void findPosition(search.signal).then(found => {
    if (search.signal.aborted) return
    searching = null
    if ('at' in found) {
      placeWhereStood = { lat: found.at.lat, lng: found.at.lng }
      return open(placeWhereStood)
    }
    wishes('refused' in found ? 'refused' : 'ask')
    if ('coarse' in found && found.coarse) near(found.coarse)
  })
}

/** The visitor moved the map or the locate button was put out before the phone's position came: a late
 *  answer would take the map from where the visitor went. It stops asking the phone. */
export function cancelOpeningWhereStanding() {
  if (!searching) return
  searching.abort()
  searching = null
  wishes('ask')
}

/** The page tells the place it shows, at each change: a place open ends the wish of /?record and a search
 *  on its way, whose late answer would replace the place the visitor opened; a place other than the one
 *  the phone's position opened is the visitor's own choice. */
export function placeShown(place: Position | null) {
  if (!place || !placeWhereStood || !samePlace(place, placeWhereStood)) {
    placeWhereStood = null
    cancelOpeningWhereStanding()
  }
  if (place) wishes(null)
}

/** Where a take recorded with `place` open is filed, given where the phone stood while it recorded: at
 *  the place, the visitor's own choice or the phone's position still; or, the phone having walked on
 *  from the place its position had opened, by more than a place's width and its own accuracy, where it
 *  stood. A page left open at the last stand filed the next takes there, 700 m off (the owner's of
 *  2026-12-16, a tester's five of 2026-12-06). */
export function placeOfATake(place: Position, stood: Stood | null): Position {
  if (!stood || !placeWhereStood || !samePlace(place, placeWhereStood)) return place
  return metresBetween(place, stood) > Math.max(SAME_PLACE_M, stood.accuracyM) ? { lat: stood.lat, lng: stood.lng } : place
}

/** The map opens the place a take was filed at, where the phone stands now. */
export function openPlaceOfATake(at: Position) {
  placeWhereStood = at
  openPlace?.(at)
}

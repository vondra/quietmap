// The address that opens the place where the visitor stands, ready to record there, /?record, which the
// map added to a phone's home screen opens (public/manifest.webmanifest), and the phone's position from
// which it and the locate button open that place. A query, not a fragment: opened while the map is open,
// it loads the page again, where a fragment would only move the open page's address.
import { parseDetailPosition, type Position } from './url-state.ts'
import { SAME_PLACE_M } from './place-rules.ts'

/** How long the phone is given, from its first answer, to find its position to within SAME_PLACE_M: a
 *  phone's GPS fixes outdoors within seconds once on, its first fixes from Wi-Fi or the cell coarser. */
const POSITION_WAIT_MS = 20_000
/** How the map asks the phone where it stands: by its GPS and afresh, as without them a phone may answer
 *  from Wi-Fi, the cell or its memory, hundreds of metres off. */
export const POSITION_OPTIONS: PositionOptions = { enableHighAccuracy: true, maximumAge: 0 }

/** Whether the page was opened to record here, read as it starts; the word then leaves the address,
 *  which a reload or a copied link would carry. A place the address names is the one it opens. */
const OPENED_TO_RECORD_HERE = (() => {
  const query = new URLSearchParams(window.location.search)
  if (!query.has('record')) return false
  query.delete('record')
  const rest = query.toString()
  window.history.replaceState(window.history.state, '', `${window.location.pathname}${rest ? `?${rest}` : ''}${window.location.hash}`)
  return parseDetailPosition(new URLSearchParams(window.location.hash.slice(1)).get('d')) === null
})()

const OPEN_THE_PLACE = 'Open your place on the map and record with its microphone.'
/** A position coarser than SAME_PLACE_M still tells where the visitor stands when it is within this:
 *  indoors and between houses a phone fixes to 30 or 40 m and gets no better; beyond a street block the
 *  place opened would be another street's. */
const COARSE_POSITION_M = 100

/** Where the visitor stands, with the phone's own accuracy (m), or what to tell them. */
type Found = { at: Position, accuracyM: number } | { problem: string }

/** The phone's position, the only one the map opens a place at (Record here's and the locate button's):
 *  at once when it is known to within SAME_PLACE_M, the distance within which the map keeps a place's
 *  recordings together; else the best it gave in POSITION_WAIT_MS when that is within COARSE_POSITION_M;
 *  else what to tell the visitor. The wait counts from the phone's first answer, a position or that it
 *  has none yet: the browser's question whether the map may know the position takes the visitor's own
 *  time, and some browsers count theirs through it. Aborted, it stops asking the phone. */
export function findPosition(signal?: AbortSignal): Promise<Found> {
  if (!('geolocation' in navigator)) return Promise.resolve({ problem: `This browser does not tell where you stand. ${OPEN_THE_PLACE}` })
  return new Promise(resolve => {
    let best: GeolocationCoordinates | null = null
    let timer: ReturnType<typeof setTimeout> | undefined
    const finish = (answer: Found) => {
      navigator.geolocation.clearWatch(watch)
      clearTimeout(timer)
      if ('at' in answer) phoneTold = true
      resolve(answer)
    }
    const taken = (coords: GeolocationCoordinates): Found => ({ at: { lat: coords.latitude, lng: coords.longitude }, accuracyM: coords.accuracy })
    const answered = () => {
      timer ??= setTimeout(() => finish(
        best && best.accuracy <= COARSE_POSITION_M ? taken(best)
          : best ? { problem: `Your position is known only to within ${Math.round(best.accuracy)} m. ${OPEN_THE_PLACE}` }
            : { problem: `Where you stand could not be found. ${OPEN_THE_PLACE}` }), POSITION_WAIT_MS)
    }
    const watch = navigator.geolocation.watchPosition(({ coords }) => {
      if (coords.accuracy <= SAME_PLACE_M) return finish(taken(coords))
      if (!best || coords.accuracy < best.accuracy) best = coords
      answered()
    }, error => {
      if (error.code === error.PERMISSION_DENIED) finish({ problem: `The map may not know where you stand. ${OPEN_THE_PLACE}` })
      else answered()
    }, { ...POSITION_OPTIONS, timeout: POSITION_WAIT_MS })
    signal?.addEventListener('abort', () => finish({ problem: '' }), { once: true })
  })
}

/** Whether the phone told this page where it stands: asked again, it asks the visitor nothing. */
let phoneTold = false

/** Where the phone stood, for a take to keep beside its place. */
export interface Stood extends Position { accuracyM: number }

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
    return best && { lat: best.latitude, lng: best.longitude, accuracyM: Math.round(best.accuracy) }
  }
}

/** The openings of the place where the visitor stands on their way, the address's as the page starts
 *  and the locate button's, each its own: none once the visitor opened a place or moved the map before
 *  the phone's position came (MapView cancels them), as a late answer replaced the place the visitor
 *  had opened meanwhile. A cancelled one stops asking the phone. */
const pendingOpenings = new Map<'start' | 'locate', AbortController>()

/** Opens the place where the visitor stands with `open`, unless it is cancelled first: what was found,
 *  or null when cancelled. The other opening on its way, superseded by this one's place, ends, and a wish
 *  to record here takes this place. */
export function openWhereStandingOnce(open: (at: Position) => void, purpose: 'start' | 'locate'): Promise<Found | null> {
  pendingOpenings.get(purpose)?.abort()
  const opening = new AbortController()
  pendingOpenings.set(purpose, opening)
  return findPosition(opening.signal).then(found => {
    if (opening.signal.aborted) return null
    pendingOpenings.delete(purpose)
    if ('at' in found) {
      for (const other of pendingOpenings.values()) other.abort()
      pendingOpenings.clear()
      if (state.wanted) change({ found })
      open(found.at)
    }
    return found
  })
}

export function cancelOpeningWhereStanding() {
  for (const opening of pendingOpenings.values()) opening.abort()
  pendingOpenings.clear()
}

/** The wish to record here, kept outside the page's components, which the search field draws anew as a
 *  place opens: found once a page, the position opens its place once, and a position found again a few
 *  metres off would open another place and end the take that had begun. */
interface RecordHereState {
  /** Until a take records or the visitor closes what was told. */
  wanted: boolean
  found: Found | null
}
let state: RecordHereState = { wanted: OPENED_TO_RECORD_HERE && window.matchMedia('(pointer: coarse)').matches, found: null }
let locating = false
const listeners = new Set<() => void>()
function change(fields: Partial<RecordHereState>) {
  state = { ...state, ...fields }
  listeners.forEach(listener => listener())
}

export const recordHere = {
  state: () => state,
  subscribe(listener: () => void) {
    listeners.add(listener)
    return () => { listeners.delete(listener) }
  },
  /** Finds where the visitor stands and opens the place there with `open`, once however often asked; a
   *  visitor who opened a place of their own meanwhile keeps it, and the wish ends, unless the locate
   *  button's opening found where the visitor stands first. */
  locate(open: (at: Position) => void) {
    if (locating || !state.wanted) return
    locating = true
    void openWhereStandingOnce(open, 'start').then(found => {
      if (found) change({ found })
      else if (!state.found) change({ wanted: false })
    })
  },
  close() {
    cancelOpeningWhereStanding()
    change({ wanted: false })
  },
}

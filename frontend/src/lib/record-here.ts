// Where the phone stands: the one watch of its position this page keeps for /?record (the address a
// task's link and the map on a phone's home screen open, which asks as the page starts), for the row that
// address leaves and for the locate button; the place the map opens there; and where a take is filed. A
// place carries who opened it, the phone's position or the visitor's hand, from the act that opened it,
// through a reload too, and a take made at the phone's place is filed where the phone stood in the take's
// own time. A query, not a fragment: opened while the map is open, it loads the page again.
import { parseDetailPosition, type Position } from './url-state.ts'
import { SAME_PLACE_M } from './place-rules.ts'
import { COARSE_POSITION_M, type Fix, type Stood } from './take-place.ts'

/** How long the phone is given, from the ask, to find its position to within SAME_PLACE_M: a phone's GPS
 *  fixes outdoors within seconds once on, its first fixes from Wi-Fi or the cell coarser. */
const POSITION_WAIT_MS = 20_000
/** How the map asks the phone where it stands: by its GPS and afresh, as without them a phone may answer
 *  from Wi-Fi, the cell or its memory, hundreds of metres off. */
export const POSITION_OPTIONS: PositionOptions = { enableHighAccuracy: true, maximumAge: 0 }
/** What /?record still asks of the page, drawn under the search field until a place is open
 *  (components/RecordHere.tsx): the phone is being asked where it stands; a tap may ask it, again; the
 *  browser does not tell. Null without the wish: another address, a desktop, or a place is open. `said`
 *  is how the last ask ended, for a screen reader. */
export interface Standing {
  wish: 'asking' | 'ask' | 'refused' | null
  said: 'found' | 'not found' | 'refused' | null
}

/** The open place's microphone (PlaceMedia), which takes the focus of the control it replaces (RecordHere). */
export const MICROPHONE_ID = 'place-microphone'

/** A word leaves the address without loading the page again. */
export function forgetWord(word: string) {
  const query = new URLSearchParams(window.location.search)
  if (!query.has(word)) return
  query.delete(word)
  const rest = query.toString().replace(/=(?=&|$)/g, '')
  window.history.replaceState(window.history.state, '', `${window.location.pathname}${rest ? `?${rest}` : ''}${window.location.hash}`)
}

const named = parseDetailPosition(new URLSearchParams(window.location.hash.slice(1)).get('d'))
/** Read as the page starts: on a touch screen, where a visitor stands at the place and the microphone
 *  is; a place the address names is the one it opens. The word leaves the address once a place is open,
 *  which a reload or a copied link then opens; until then it stays, for the page opened in another browser. */
let standing: Standing = {
  wish: new URLSearchParams(window.location.search).has('record') && window.matchMedia('(pointer: coarse)').matches && named === null ? 'ask' : null,
  said: null,
}
if (!standing.wish) forgetWord('record')
const listeners = new Set<() => void>()
function stands(next: Partial<Standing>) {
  // Once a place was open the wish is over: a place the visitor opens later is theirs.
  const wish = standing.wish === null ? null : next.wish === undefined ? standing.wish : next.wish
  const said = next.said === undefined ? standing.said : next.said
  if (wish === standing.wish && said === standing.said) return
  standing = { wish, said }
  if (!wish) forgetWord('record')
  listeners.forEach(listener => listener())
}

/** The place the phone's position opened, while it is the one shown: told by its very point, which only
 *  that act gives, and kept for the tab, so that a page loaded again with it in the address knows it too. */
const KEPT = 'quietmap.place-by-phone'
const keptAs = (place: Position) => `${place.lat},${place.lng}`
let placeByPhone: Position | null = null
function byPhone(place: Position | null) {
  placeByPhone = place
  try {
    if (place) sessionStorage.setItem(KEPT, keptAs(place))
    else sessionStorage.removeItem(KEPT)
  } catch { /* A browser without storage knows it until a reload. */ }
}
try {
  if (named && sessionStorage.getItem(KEPT) === keptAs(named)) placeByPhone = { lat: named.lat, lng: named.lng }
} catch { /* As above. */ }

/** The one watch of the phone's position, from the first ask until the browser refuses; paused while the
 *  page is not seen. */
let watch: number | null = null
let watched = false
/** Whether the phone ever told this page where it stands. */
let told = false
/** The newest fix, and while a take records every fix since it began. */
let fixes: Fix[] = []
let taking = false
/** The wish to open the place where the phone stands, on its way: the best fix so far, and whether the
 *  wait for a better one has passed. */
let opening: { best: Fix | null, waited: boolean, wait: ReturnType<typeof setTimeout> } | null = null
/** How the map opens a place and goes to a circle the phone may stand in (MapView's). */
let map: { open: (at: Position) => void, near: (at: Stood) => void } | null = null

function watches() {
  if (watch !== null) navigator.geolocation.clearWatch(watch)
  watched = true
  watch = navigator.geolocation.watchPosition(({ coords }) => {
    const fix = { lat: coords.latitude, lng: coords.longitude, accuracyM: Math.round(coords.accuracy), time: Date.now() }
    told = true
    fixes = taking ? [...fixes, fix] : [fix]
    if (!opening) return
    if (fix.accuracyM <= (opening.waited ? COARSE_POSITION_M : SAME_PLACE_M)) return opens(fix)
    if (!opening.best || fix.accuracyM < opening.best.accuracyM) opening.best = fix
  }, error => {
    // Only the refusal ends the watch: a phone with no position yet answers an error and then a fix.
    if (error.code !== error.PERMISSION_DENIED) return
    refused()
  }, POSITION_OPTIONS)
}

function refused() {
  if (watch !== null) navigator.geolocation.clearWatch(watch)
  watch = null
  watched = false
  fixes = []
  if (!opening) return
  clearTimeout(opening.wait)
  opening = null
  stands({ wish: 'refused', said: 'refused' })
}

function opens(fix: Fix) {
  clearTimeout(opening?.wait)
  opening = null
  const place = { lat: fix.lat, lng: fix.lng }
  byPhone(place)
  stands({ said: 'found' })
  map?.open(place)
}

// Unseen, the phone may move: the fixes kept are dropped as the page comes back, and the watch begins anew.
document.addEventListener('visibilitychange', () => {
  if (!watched) return
  if (document.visibilityState === 'visible') {
    if (!taking) fixes = []
    watches()
  } else if (watch !== null) {
    navigator.geolocation.clearWatch(watch)
    watch = null
  }
})
// A page loaded again with the phone's place in its address goes on watching, as it did before.
if (placeByPhone && 'geolocation' in navigator) watches()

export const recordHere = {
  standing: () => standing,
  subscribe(listener: () => void) {
    listeners.add(listener)
    return () => { listeners.delete(listener) }
  },
  /** The map says how it opens a place, and how it goes to a circle the phone may stand in. */
  opensWith(open: (at: Position) => void, near: (at: Stood) => void) {
    map = { open, near }
  },

  /** Asks the phone where it stands, to open the place there: at once at a fix within SAME_PLACE_M, the
   *  distance within which the map keeps a place's recordings together; else, POSITION_WAIT_MS after the
   *  ask, at the best fix within COARSE_POSITION_M, or the map goes to the coarser one's circle and the
   *  visitor chooses. The wait is the page's own, from the ask: no answer of the browser's holds it, and
   *  a fix that comes after it still opens the place, until the visitor moved the map or opened one. In
   *  a tap it is a new question to the browser, which some ask of their visitor only then. */
  ask() {
    if (!('geolocation' in navigator)) return stands({ wish: 'refused', said: 'refused' })
    clearTimeout(opening?.wait)
    opening = {
      best: null,
      waited: false,
      wait: setTimeout(() => {
        if (!opening) return
        if (opening.best && opening.best.accuracyM <= COARSE_POSITION_M) return opens(opening.best)
        opening.waited = true
        stands({ wish: 'ask', said: 'not found' })
        if (opening.best) map?.near(opening.best)
      }, POSITION_WAIT_MS),
    }
    stands({ wish: 'asking', said: null })
    watches()
  },

  /** The visitor moved the map, or the locate button was put out, before the phone's position came: a
   *  late answer would take the map from where the visitor went. A phone that has not told yet is asked
   *  no more; one that has is watched on, for a take. */
  cancel() {
    if (!opening) return
    clearTimeout(opening.wait)
    opening = null
    if (!told && watch !== null) {
      navigator.geolocation.clearWatch(watch)
      watch = null
      watched = false
    }
    stands({ wish: 'ask' })
  },

  /** The page tells the place it shows, at each change. Any place but the very one the phone's position
   *  opened is the visitor's own, however near, and no late fix replaces it; a place open ends the wish. */
  shows(place: Position | null) {
    if (!place || !placeByPhone || keptAs(place) !== keptAs(placeByPhone)) {
      byPhone(null)
      recordHere.cancel()
    }
    if (place) stands({ wish: null })
  },

  /** Whether `place` is the one the phone's position opened: a take captures it as it starts. */
  openedByPhone: (place: Position) => placeByPhone !== null && keptAs(place) === keptAs(placeByPhone),

  /** Keeps the phone's fixes while a take records; the function returned ends that and gives them, the
   *  newest from before the take first. */
  fixesOfATake(): () => Fix[] {
    taking = true
    return () => {
      taking = false
      const taken = fixes
      fixes = fixes.slice(-1)
      return taken
    }
  },

  /** The map opens the place a take was filed at, where the phone stands now. */
  followsATake(place: Position) {
    byPhone(place)
    map?.open(place)
  },
}

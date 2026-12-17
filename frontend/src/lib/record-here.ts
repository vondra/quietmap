// Where the phone stands: the one watch of its position this page keeps for /?record (the address a
// task's link and the map on a phone's home screen open, which asks as the page starts), for the row that
// address leaves and for the locate button; the place the map opens there; and where a take is filed. A
// place carries who opened it, the phone's position or the visitor's hand, from the act that opened it,
// through a reload too, and a take made at the phone's place is filed where the phone stood in the take's
// own time. A query, not a fragment: opened while the map is open, it loads the page again.
import { parseHash, type Position } from './url-state.ts'
import { SAME_PLACE_M } from './place-rules.ts'
import { AT_THE_PHONES_PLACE, HANDED_OVER } from './real-browser.ts'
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
 *  is how the last ask ended, for a screen reader, where what is drawn does not say it (a refusal does). */
export interface Standing {
  wish: 'asking' | 'ask' | 'refused' | null
  said: 'found' | 'not found' | null
  /** The circle the phone may stand in, the best it gave in an ask that found no place: drawn on the map
   *  for the visitor to open their place in (WhereStandingCircle). The wish's alone: a visitor who came
   *  for the map and asks by the locate button has the control's own circle. */
  circle: Stood | null
}

/** The open place's microphone (PlaceMedia), which takes the focus of the control it replaces (RecordHere). */
export const MICROPHONE_ID = 'place-microphone'

/** What the tab keeps through a reload, a word under a key; a browser without storage keeps it until one. */
export const tabKeeps = {
  get(key: string): string | null {
    try { return sessionStorage.getItem(key) } catch { return null }
  },
  /** Whether it was kept. */
  set(key: string, word: string | null): boolean {
    try {
      if (word === null) sessionStorage.removeItem(key)
      else sessionStorage.setItem(key, word)
      return true
    } catch {
      return false
    }
  },
}

/** The address's query changes without loading the page again. */
function queryBecomes(change: (query: URLSearchParams) => void) {
  const query = new URLSearchParams(window.location.search)
  change(query)
  const rest = query.toString().replace(/=(?=&|$)/g, '')
  window.history.replaceState(window.history.state, '', `${window.location.pathname}${rest ? `?${rest}` : ''}${window.location.hash}`)
}
/** A word leaves the address. */
export const forgetWord = (word: string) => queryBecomes(query => query.delete(word))

const named = parseHash().detailPosition
/** Whether this page is one loaded again: what the tab keeps of the page before is then this page's too. */
const loadedAgain = (performance.getEntriesByType('navigation')[0] as PerformanceNavigationTiming | undefined)?.type === 'reload'
/** Whether the visitor came to record: by /?record, or handed over from an app's browser, on a touch
 *  screen; so this page, and the same page loaded again, not the next address followed in the tab. The
 *  place then shows its microphone as a button with its word, not an icon to guess (PlaceMedia; a tester
 *  on a Pixel, 2026-12-17). */
const CAME_TO_RECORD = 'quietmap.came-to-record'
export const cameToRecord = window.matchMedia('(pointer: coarse)').matches
  && (['record', HANDED_OVER].some(word => new URLSearchParams(window.location.search).has(word)) || (loadedAgain && tabKeeps.get(CAME_TO_RECORD) !== null))
tabKeeps.set(CAME_TO_RECORD, cameToRecord ? '1' : null)
/** Read as the page starts: on a touch screen, where a visitor stands at the place and the microphone
 *  is; a place the address names is the one it opens. The word leaves the address once a place is open,
 *  which a reload or a copied link then opens; until then it stays, for the page opened in another browser. */
let standing: Standing = {
  wish: new URLSearchParams(window.location.search).has('record') && window.matchMedia('(pointer: coarse)').matches && named === null ? 'ask' : null,
  said: null,
  circle: null,
}
if (!standing.wish) forgetWord('record')
const listeners = new Set<() => void>()
/** The browser's own word on the position, asked for at its first refusal (a browser gives one, but Safari
 *  before 16), and what it said at the last. */
let permission: PermissionStatus | undefined
let refusedAs: PermissionState | undefined
function stands(change: Partial<Standing>, again = false) {
  const next = { ...standing, ...change }
  // Once a place was open the wish is over: a place the visitor opens later is theirs. Only the refusal
  // of a phone the page was following is told `again`, beside the place.
  if (standing.wish === null && !again) next.wish = null
  // The browser's change of the permission is listened to only while it refuses.
  if (permission) permission.onchange = next.wish === 'refused' ? looksAgain : null
  // The circle is one ask's coarse answer, until a place opens or the phone refuses. Asked again (a tap,
  // the page shown again) it stays while that ask is on its way: the map is there already.
  if (!next.wish || next.wish === 'refused' || next.said === 'found') next.circle = null
  if (next.wish === standing.wish && next.said === standing.said && next.circle === standing.circle) return
  standing = next
  if (!next.wish) forgetWord('record')
  listeners.forEach(listener => listener())
}

/** The place the phone's position opened, while it is the one shown: the very selection that act made,
 *  so that the same point chosen again by hand, from the history or a link, is the visitor's. A reload of
 *  the page keeps it: the point is kept for the tab, and the page that starts by a reload with that point
 *  in its address takes its starting place for the phone's; so does the page another browser handed the
 *  phone's place to (real-browser.ts). */
const KEPT = 'quietmap.place-by-phone'
const keptAs = (place: Position) => `${place.lat},${place.lng}`
let startsAtThePhonesPlace = named !== null && (new URLSearchParams(window.location.search).get(HANDED_OVER) === AT_THE_PHONES_PLACE
  || (loadedAgain && tabKeeps.get(KEPT) === keptAs(named)))
let placeByPhone: Position | null = null
function byPhone(place: Position | null) {
  placeByPhone = place
  tabKeeps.set(KEPT, place && keptAs(place))
  // A hand-over's mark still in the address (the tab could not keep it) says the place is the phone's no more.
  if (!place && new URLSearchParams(window.location.search).get(HANDED_OVER) === AT_THE_PHONES_PLACE) queryBecomes(query => query.set(HANDED_OVER, ''))
}
if (!startsAtThePhonesPlace) tabKeeps.set(KEPT, null)

/** The one watch of the phone's position, from the first ask until the browser refuses; while the page is
 *  not seen it is cleared, its number kept for the page to watch again. */
let watch: number | null = null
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
  watch = navigator.geolocation.watchPosition(({ coords, timestamp }) => {
    // The fix's own time, when the phone took it: a callback may come late, into a take the fix is not of.
    const fix = { lat: coords.latitude, lng: coords.longitude, accuracyM: coords.accuracy, time: timestamp }
    if (taking) fixes.push(fix)
    else fixes = [fix]
    if (!opening) return
    if (fix.accuracyM <= (opening.waited ? COARSE_POSITION_M : SAME_PLACE_M)) return opens(fix)
    if (opening.best && fix.accuracyM >= opening.best.accuracyM) return
    opening.best = fix
    // After the wait, a coarse fix that is the best so far takes the map to its circle too.
    if (opening.waited) circles(fix)
  }, error => {
    // Only the refusal ends the watch: a phone with no position yet answers an error and then a fix.
    if (error.code === error.PERMISSION_DENIED) refused()
  }, POSITION_OPTIONS)
}

/** The browser refuses the position. Told where the page asked to open the place, and where it was
 *  following the phone at a place the phone had opened (after a reload, in the browser the place was
 *  handed to): the phone vouches for that place no more, so it is the visitor's from here, its takes
 *  filed at it, and the page says so as any refusal. */
function refused() {
  if (watch !== null) navigator.geolocation.clearWatch(watch)
  watch = null
  fixes = []
  const followed = startsAtThePhonesPlace || placeByPhone !== null
  startsAtThePhonesPlace = false
  byPhone(null)
  if (!opening && !followed) return
  clearTimeout(opening?.wait)
  opening = null
  stands({ wish: 'refused', said: null }, true)
  const told = (status: PermissionStatus) => {
    permission = status
    refusedAs = status.state
    stands({})
  }
  if (permission) told(permission)
  else void navigator.permissions?.query({ name: 'geolocation' }).then(told, () => {})
}

/** Refused, the page looks whether the browser has changed its word since, without being loaded again:
 *  when the browser tells a change of the permission, and as the page is shown again (Safari tells no
 *  change). Allowed, the phone is asked at once: the visitor has just said yes. To be asked for again, the
 *  button that asks is back. */
function looksAgain() {
  if (standing.wish !== 'refused' || !permission || permission.state === refusedAs) return
  if (permission.state === 'granted') recordHere.ask()
  else if (permission.state === 'prompt') stands({ wish: 'ask' })
}

/** The map goes to the circle a coarse fix says the phone may stand in, and the wish's page draws it. */
function circles(fix: Stood) {
  stands({ circle: fix })
  map?.near(fix)
}

function opens(fix: Fix) {
  clearTimeout(opening?.wait)
  opening = null
  const place = { lat: fix.lat, lng: fix.lng }
  byPhone(place)
  stands({ said: 'found' })
  map?.open(place)
}

// Unseen, the phone may move: the fixes kept are dropped as the page comes back, and the watch begins anew,
// an ask on its way with it, whose best fix and wait were of where the phone stood before.
document.addEventListener('visibilitychange', () => {
  if (watch === null) return looksAgain()
  if (document.visibilityState === 'hidden') {
    clearTimeout(opening?.wait)
    return navigator.geolocation.clearWatch(watch)
  }
  if (!taking) fixes = []
  if (opening) recordHere.ask()
  else watches()
})
// A page loaded again with the phone's place in its address goes on watching, as it did before.
if (startsAtThePhonesPlace && 'geolocation' in navigator) watches()

export const recordHere = {
  standing: () => standing,
  subscribe(listener: () => void) {
    listeners.add(listener)
    return () => { listeners.delete(listener) }
  },
  /** The map says how it opens a place (the very selection given, which then is the place shown), how it
   *  goes to a circle the phone may stand in, and the place the page started with. */
  opensWith(open: (at: Position) => void, near: (at: Stood) => void, started: Position | null) {
    map = { open, near }
    // Once: a map drawn again later starts with whatever place is open then.
    if (startsAtThePhonesPlace) byPhone(started)
    startsAtThePhonesPlace = false
  },

  /** Asks the phone where it stands, to open the place there: at once at a fix within SAME_PLACE_M, the
   *  distance within which the map keeps a place's recordings together; else, POSITION_WAIT_MS after the
   *  ask, at the best fix within COARSE_POSITION_M, or the map goes to the coarser one's circle and the
   *  visitor chooses. The wait is the page's own, from the ask: no answer of the browser's holds it, and
   *  a fix that comes after it still opens the place, until the visitor moved the map or opened one. In
   *  a tap it is a new question to the browser, which some ask of their visitor only then. */
  ask() {
    if (!('geolocation' in navigator)) return stands({ wish: 'refused', said: null })
    clearTimeout(opening?.wait)
    opening = {
      best: null,
      waited: false,
      wait: setTimeout(() => {
        if (!opening) return
        if (opening.best && opening.best.accuracyM <= COARSE_POSITION_M) return opens(opening.best)
        opening.waited = true
        // The wait passed: a circle of an ask before, where the phone may stand no more, is gone.
        stands({ wish: 'ask', said: 'not found', circle: null })
        if (opening.best) circles(opening.best)
      }, POSITION_WAIT_MS),
    }
    stands({ wish: 'asking', said: null })
    watches()
  },

  /** The visitor moved the map, or the locate button was put out, before the phone's position came: a
   *  late answer would take the map from where the visitor went. A phone that has told nothing is asked no
   *  more; one that has is watched on, for a take. */
  cancel() {
    if (!opening) return
    clearTimeout(opening.wait)
    opening = null
    if (!fixes.length && watch !== null) {
      navigator.geolocation.clearWatch(watch)
      watch = null
    }
    stands({ wish: 'ask' })
  },

  /** The page tells the place it shows, at each change. Any selection but the very one the phone's
   *  position made is the visitor's own, the same point too, and no late fix replaces it; a place open ends
   *  the wish. */
  shows(place: Position | null) {
    if (!place || place !== placeByPhone) {
      byPhone(null)
      recordHere.cancel()
    }
    if (place) stands({ wish: null })
  },

  /** The visitor chose the place by the address itself (a link in the page, Back): the same point too
   *  is then theirs, though the page keeps its selection, and its answer, for it. */
  byHand() {
    byPhone(null)
    recordHere.cancel()
  },

  /** Whether the place shown is one the phone's position opened, for the address handed to another browser. */
  atThePhonesPlace: () => placeByPhone !== null,

  /** Whether `place` is the one the phone's position opened: a take captures it as it starts. */
  openedByPhone: (place: Position) => place === placeByPhone,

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

// The address that records where the visitor stands, /?record, which the home-screen icon's "Record
// here" shortcut opens (public/manifest.webmanifest), and the phone's position found for it. A query,
// not a fragment: opened while the map is open, it loads the page again, where a fragment would only
// move the open page's address.
import type { Position } from './url-state.ts'
import { SAME_PLACE_M } from './place-rules.ts'

export const RECORD_HERE_ADDRESS = '/?record'
/** The take the address makes, stopped by itself: long enough for a level, short enough to stand still
 *  for before the phone goes back into a pocket; a longer one is the place's own microphone's. */
export const RECORD_HERE_S = 30
/** How long the phone is given to find its position to within SAME_PLACE_M: a phone's GPS fixes
 *  outdoors within seconds once on, its first fixes from Wi-Fi or the cell coarser. */
const POSITION_WAIT_MS = 20_000

/** Whether the page was opened to record here, read as it starts; the word then leaves the address,
 *  which a reload or a copied link would carry. */
export const OPENED_TO_RECORD_HERE = (() => {
  const query = new URLSearchParams(window.location.search)
  if (!query.has('record')) return false
  query.delete('record')
  const rest = query.toString()
  window.history.replaceState(window.history.state, '', `${window.location.pathname}${rest ? `?${rest}` : ''}${window.location.hash}`)
  return true
})()

const OPEN_THE_PLACE = 'Open your place on the map and record with its microphone.'

/** The phone's position to within SAME_PLACE_M, the distance within which the map keeps a place's
 *  recordings together, so that a take lands at the place it was made; else what to tell the visitor. */
export function findPosition(): Promise<{ at: Position } | { problem: string }> {
  if (!('geolocation' in navigator)) return Promise.resolve({ problem: `This browser does not tell where you stand. ${OPEN_THE_PLACE}` })
  return new Promise(resolve => {
    let closest: number | null = null
    const finish = (answer: { at: Position } | { problem: string }) => {
      navigator.geolocation.clearWatch(watch)
      clearTimeout(timer)
      resolve(answer)
    }
    const watch = navigator.geolocation.watchPosition(({ coords }) => {
      if (coords.accuracy <= SAME_PLACE_M) finish({ at: { lat: coords.latitude, lng: coords.longitude } })
      else closest = Math.min(closest ?? Infinity, coords.accuracy)
    }, error => {
      // Unavailable or late, the watch goes on until the wait ends.
      if (error.code === error.PERMISSION_DENIED) finish({ problem: `The map may not know where you stand. ${OPEN_THE_PLACE}` })
    }, { enableHighAccuracy: true, maximumAge: 0 })
    const timer = setTimeout(() => finish({
      problem: closest === null
        ? `Where you stand could not be found. ${OPEN_THE_PLACE}`
        : `Your position is known only to within ${Math.round(closest)} m. ${OPEN_THE_PLACE}`,
    }), POSITION_WAIT_MS)
  })
}

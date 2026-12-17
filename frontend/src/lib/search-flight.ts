/** A flight to a search's result or a place of the history: the popup opens only when the map really
 *  arrived there. */
import { DESKTOP_QUERY } from '../hooks/useIsDesktop.ts'

/** A search's result is shown at this zoom; a place of the history at least at it. */
export const SEARCH_FLIGHT_ZOOM = 14
/** A house-number result is shown closer, its building and the outline drawn around it in sight (the
 *  map's own limit may stop it short). */
export const ADDRESS_FLIGHT_ZOOM = 17

/** Whether a flight to a chosen place is on its way. The place open is being left then, and no take
 *  begins at it (PlaceMedia): begun in the flight, it took the place left for its own, the phone's if the
 *  phone had opened it, and ended at the arrival. */
let flying = false
const watchers = new Set<() => void>()
export const searchFlight = {
  flying: () => flying,
  subscribe(watcher: () => void) {
    watchers.add(watcher)
    return () => { watchers.delete(watcher) }
  },
  flies(now: boolean) {
    if (flying === now) return
    flying = now
    watchers.forEach(watcher => watcher())
  },
}

// ~0.1 m: flyTo lands on the target within float error; an interrupted flight
// (a hash jump, a drag) is metres or more away. Longitudes compare modulo 360: a flight takes the
// short way across the antimeridian and lands in the next world copy (181 as -179).
const ARRIVAL_TOLERANCE_DEG = 1e-6

/** Where a flight lands the place in the map: below the search field, and on a phone above the sheet
 *  its popup opens in, leaving the place a band of its own on a low screen (a phone turned: 375 px). */
export function searchFlightPadding(): { top: number; bottom: number; left: number; right: number } {
  const bottom = window.matchMedia(DESKTOP_QUERY).matches ? 0 : Math.max(0, Math.min(350, window.innerHeight - 2 * 120))
  return { top: 120, bottom, left: 0, right: 0 }
}

/**
 * MapLibre fires `moveend` for an interrupted flight too (`stop()` →
 * `_afterEase`, same event data), so the event alone cannot tell arrival from
 * a hash navigation during the 1.5 s flight — which then reopened the popup at
 * the stale search result over the link's own `d=` (review 2026-09-10).
 */
export function searchFlightArrived(
  view: { lat: number; lng: number; zoom: number },
  target: { lat: number; lon: number; zoom: number },
): boolean {
  return Math.abs(view.lat - target.lat) < ARRIVAL_TOLERANCE_DEG
    && Math.abs(((view.lng - target.lon + 540) % 360) - 180) < ARRIVAL_TOLERANCE_DEG
    && Math.abs(view.zoom - target.zoom) < ARRIVAL_TOLERANCE_DEG
}

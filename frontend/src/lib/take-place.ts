// Where a take is filed: at the place it began at, or where the phone stood in the take's own time, by
// the fixes the page's watch of the phone kept (record-here.ts) and by who opened the place.
import { SAME_PLACE_M, metresBetween } from './place-rules.ts'

type Position = { lat: number, lng: number }
/** Where the phone stood, with its own accuracy (m), as the phone gave it: rounded only where it is kept. */
export interface Stood extends Position { accuracyM: number }
/** A position the phone gave, and when the phone took it (ms, the clock of a take's first sample). */
export interface Fix extends Stood { time: number }

/** A position coarser than SAME_PLACE_M still tells where the visitor stands when it is within this:
 *  indoors and between houses a phone fixes to 30 or 40 m and gets no better; beyond a street block the
 *  place opened would be another street's. */
export const COARSE_POSITION_M = 100

/** Where the phone stood for a take whose first sample came at `from`: the latest fix of the take's own
 *  time within COARSE_POSITION_M, else the latest coarser one; before any came in that time, the newest
 *  from before it. A sharper fix from earlier does not outweigh where the phone stood later. */
export function whereStood(fixes: Fix[], from: number): Stood | null {
  const during = fixes.filter(fix => fix.time >= from)
  const taken = during.length ? during : fixes.slice(-1)
  const fix = [...taken].reverse().find(each => each.accuracyM <= COARSE_POSITION_M) ?? taken.at(-1)
  return fix ? { lat: fix.lat, lng: fix.lng, accuracyM: fix.accuracyM } : null
}

/** Where a take is filed: at the place it began at, when the visitor's hand opened that, or the phone
 *  stood there still; where the phone stood, when its position had opened the place and it stood further
 *  from it than a place's width and than the fix's own accuracy. A page left open at the last stand filed
 *  the next takes there, 700 m off (the owner's of 2026-12-16, a tester's five of 2026-12-06). */
export function placeOfATake(place: Position, openedByPhone: boolean, stood: Stood | null): Position {
  if (!openedByPhone || !stood) return place
  return metresBetween(place, stood) > Math.max(SAME_PLACE_M, stood.accuracyM) ? { lat: stood.lat, lng: stood.lng } : place
}

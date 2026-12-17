// The part of the map the floating controls leave in sight, which the camera frames what it shows in
// (an opened row's segments, the reachable area): fitBounds' padding.
import type { MapRef } from 'react-map-gl/maplibre'
import { DESKTOP_QUERY } from '../hooks/useIsDesktop'
import { sheetTop } from './MobileDetailSheet'

/** The desktop popup's column on the right: its width and two gutters (index.css's
 *  --map-card-column and --map-gutter). */
const CARD_COLUMN_PX = 360 + 2 * 12
/** The least height a frame is fitted into below the search bar. */
const MIN_BAND_PX = 120

/** Clear of the search bar with what stands under its field (the open place's row, its panels), and
 *  of the popup's card column on a desktop or of its sheet on a phone. */
export function framePadding(container: HTMLElement) {
  const desktop = window.matchMedia(DESKTOP_QUERY).matches
  const height = container.clientHeight
  const bar = document.querySelector('.map-top-bar')?.getBoundingClientRect().bottom ?? 60
  const bottom = desktop ? 48 : height - sheetTop(height) + 12
  // A short screen under a tall card leaves too little between them (MapLibre fits nothing into
  // none): the frame then reaches up behind the card.
  const top = height - bottom - bar - 12 >= MIN_BAND_PX ? bar + 12 : 12
  return desktop ? { top, bottom, left: 48, right: CARD_COLUMN_PX + 24 } : { top, bottom, left: 24, right: 24 }
}

/** The padding to ask fitBounds for, of `room`: MapLibre adds the camera's own padding (a flight's, under the
 *  search field and above a phone's sheet) to it, so only what that lacks of the room is asked. Counted
 *  twice, a low phone's window had no height left after a search, and the frame did not move. */
export function fitPadding(map: MapRef, room = framePadding(map.getContainer())) {
  const own = map.getPadding()
  const lacking = (side: keyof typeof room) => Math.max(0, room[side] - (own[side] ?? 0))
  return { top: lacking('top'), right: lacking('right'), bottom: lacking('bottom'), left: lacking('left') }
}

// The circle the phone may stand in, drawn when its position came coarser than a street block and no place
// was opened for it (record-here.ts says while): the visitor sees where on the map to look, and a tap in
// it opens their place. Its ring is white-edged, to stand out from the noise's colours (2 px of blue on them
// were not seen in Brave on a Pixel, 2026-12-17), and its layers are the map's topmost, added last and moved
// by no one: every noise layer keeps under the labels and the app's own layers (overlay-anchor.ts).
import { useMemo, useSyncExternalStore } from 'react'
import { Layer, Source } from 'react-map-gl/maplibre'
import { METRES_PER_DEGREE } from '../lib/place-rules'
import { recordHere } from '../lib/record-here'

/** The locate button's blue. */
const BLUE = '#1565c0'
const POINTS = 64

export default function WhereStandingCircle() {
  const { circle: at } = useSyncExternalStore(recordHere.subscribe, recordHere.standing)
  const circle = useMemo((): GeoJSON.Feature | null => at && ({
    type: 'Feature',
    properties: {},
    geometry: {
      type: 'Polygon',
      coordinates: [Array.from({ length: POINTS + 1 }, (_, k) => {
        const bearing = (k % POINTS) / POINTS * 2 * Math.PI
        return [
          at.lng + at.accuracyM * Math.sin(bearing) / (METRES_PER_DEGREE * Math.cos(at.lat * Math.PI / 180)),
          at.lat + at.accuracyM * Math.cos(bearing) / METRES_PER_DEGREE,
        ]
      })],
    },
  }), [at])
  return circle && (
    <Source id="where-standing" type="geojson" data={circle}>
      <Layer id="where-standing-fill" type="fill" paint={{ 'fill-color': BLUE, 'fill-opacity': 0.15 }} />
      <Layer id="where-standing-edge-white" type="line" paint={{ 'line-color': '#fff', 'line-width': 7 }} />
      <Layer id="where-standing-edge" type="line" paint={{ 'line-color': BLUE, 'line-width': 3 }} />
    </Source>
  )
}

// The map's colour scale in its corner: the levels of the quantity shown on their colours, from clear
// (quiet) to the loudest, as the map paints them over white; a click opens their section of The noise map.
import { createPortal } from 'react-dom'
import { useControl } from 'react-map-gl/maplibre'
import { paletteStops } from '../lib/heatmap-palette'
import type { Metric } from '../lib/hm3-decoder'

const UNIT: Record<Metric, string> = { nden: 'sone', lden: 'dB Lden' }
/** The section of The noise map that gives each quantity's levels. */
const SECTION: Record<Metric, string> = { nden: 'colours', lden: 'lden' }
/** What the colours hold, and the everyday sources Data preparation names as not modelled. */
const COLOURS_HOLD = 'The noise of roads, railways, aircraft, industry, buildings and ships. Music, events, building sites and deliveries are not on the map.'

type Rgb = readonly number[]
const cssColour = (rgb: Rgb) => `rgb(${rgb.join(' ')})`

/** White text on a colour whose relative luminance (WCAG's) is under 0.179, where white and black
 *  contrast with it equally; dark text on the lighter colours. */
function textOn(rgb: Rgb): string {
  const [r, g, b] = rgb.map(c => c / 255).map(c => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4))
  return 0.2126 * r + 0.7152 * g + 0.0722 * b < 0.179 ? 'text-white' : 'text-neutral-900'
}

export default function ColourScale({ metric }: { metric: Metric }) {
  // A control of the map's corner, so that it keeps its place in the corner's row beside the credit
  // and the ⓘ (index.css); React draws into it.
  const { element } = useControl(() => {
    const element = document.createElement('div')
    element.className = 'maplibregl-ctrl colour-scale'
    return { element, onAdd: () => element, onRemove: () => element.remove() }
  }, { position: 'bottom-right' })
  const stops = paletteStops(metric)
  const [first, last] = [stops[0], stops[stops.length - 1]]
  // Each level in the middle of its cell, its colour blended into the next as the map blends them.
  const gradient = `linear-gradient(to right, ${stops.map((stop, at) => `${cssColour(stop.rgb)} ${(at + 0.5) / stops.length * 100}%`).join(', ')})`
  return createPortal(
    <a href={`/about/the-noise-map#${SECTION[metric]}`} title={COLOURS_HOLD} data-testid="colour-scale"
      className="flex h-6 max-w-[calc(100vw-20px)] overflow-hidden rounded text-xs leading-6 shadow-[0_0_0_2px_rgba(0,0,0,.1)]">
      <span className="sr-only">
        {`Colour scale in ${UNIT[metric]}: ${first.name} (quiet) under ${first.level}, ${stops.slice(1).map(stop => `${stop.name} ${stop.level}`).join(', ')} and more`}
      </span>
      {/* On a screen narrower than the strip (a phone's text enlarged) the levels' cells give way. */}
      <span aria-hidden className={`shrink-0 px-1.5 font-medium ${textOn(first.rgb)}`} style={{ background: cssColour(first.rgb) }}>quiet</span>
      <span aria-hidden className="flex min-w-0 font-semibold tabular-nums" style={{ backgroundImage: gradient }}>
        {stops.map(stop => <span key={stop.level} className={`w-6 min-w-0 shrink text-center ${textOn(stop.rgb)}`}>{stop.level}</span>)}
      </span>
      <span aria-hidden className={`shrink-0 px-1.5 font-medium ${textOn(last.rgb)}`} style={{ background: cssColour(last.rgb) }}>{UNIT[metric]}</span>
    </a>,
    element,
  )
}

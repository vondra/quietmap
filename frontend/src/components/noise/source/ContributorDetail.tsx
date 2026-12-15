// The opened body of a source row, a block apart from the next: a contributor's class and the facts
// of its layer, its sound path, its levels by period and how loud it sounds alone, then its
// segments, computed when opened; the aircraft layer's makeup, its levels and loudness alone, the
// flights of a day by their peak level here and its loudest flights.
import type { AircraftEvents, AircraftKind, Contributor, ContributorPart, PeriodLevels, TopFlight } from '../../../types/noise'
import { fmtCount, fmtDbValue, fmtPercent, fmtSone, wholePercents } from '../../../utils/formatters'
import { TEXT_LINK } from '../../ui/button'
import { FadingText } from '../../ui/fading-text'
import { HoverText } from '../../ui/hover-text'
import { aircraftEventRows } from '../aircraft-events'
import { aircraftKindShares, contributorClass, labelNamesClass, partLabel, subtypeLabel } from '../labels'
import { SegmentsSection, type SegmentsClick } from '../segments/SegmentsSection'
import { CAPTION, COLUMN_NAME, DETAIL_TEXT, DetailTable, lineRow } from '../shared'
import { MetadataRows } from './MetadataRows'
import { PathTable } from './PathTable'
import { TopFlightsTable } from './TopFlightsTable'

const DETAIL = `mb-2 ml-2 mr-5 space-y-2 ${DETAIL_TEXT}`

const LEVELS_TOOLTIP = 'The level here by period (local time): day 07–19, evening 19–23, night 23–07.\n'
  + 'Lden counts the evening 5 dB and the night 10 dB louder.'

const ALONE_TOOLTIP = 'How loud this source would sound over the day if nothing else sounded\n'
  + '(Nden). Sources do not add up in sone: the row shows its share of the place.'

/** The level by day, evening and night, and Lden; how loud it sounds alone over the day (Nden),
 *  once the final update tells. */
function LevelsTable({ received, alone }: { received: PeriodLevels, alone?: number | null }) {
  return (
    <>
      <DetailTable
        head={['', 'Day', 'Evening', 'Night', 'Lden']}
        rows={[[
          <HoverText title={LEVELS_TOOLTIP}>dB</HoverText>,
          ...[received.ld, received.le, received.ln, received.lden].map(fmtDbValue),
        ]]}
      />
      {alone != null && <div><HoverText title={ALONE_TOOLTIP}>Alone</HoverText>: {fmtSone(alone)} sone</div>}
    </>
  )
}

const PARTS_TOOLTIP = 'What makes its sound: each part\'s level and its share of this source\'s\nloudness. Building: its ventilation, cooling and heating.'

/** An object's parts: each one's level here and its share of the row's loudness. */
function PartsTable({ parts, rowName }: { parts: ContributorPart[], rowName: string }) {
  const percents = parts.every(part => part.share != null)
    ? wholePercents(parts.map(part => part.share!))
    : []
  return (
    <DetailTable
      head={[<HoverText title={PARTS_TOOLTIP}>Breakdown</HoverText>, 'dB Lden', 'Share']}
      rows={parts.map((part, k) => [
        partLabel(part.source_type, part.metadata, rowName),
        fmtDbValue(part.received.lden),
        percents[k] == null ? '' : fmtPercent(percents[k]),
      ])}
    />
  )
}

/** `click`: the answered click its segments are computed for (none before the final answer). */
export function ContributorDetail({ c, click }: { c: Contributor, click?: SegmentsClick }) {
  return (
    <div className={DETAIL}>
      <div>
        {/* The row shows the name; the class goes here unless the row's label already says it. */}
        {!labelNamesClass(c) && <div>{subtypeLabel(c.source_type, contributorClass(c))}</div>}
        <MetadataRows c={c} />
      </div>
      {c.parts && c.parts.length > 1 && <PartsTable parts={c.parts} rowName={c.name} />}
      {c.path && <PathTable path={c.path} />}
      <LevelsTable received={c.received} alone={c.nden_sone} />
      {click && <SegmentsSection c={c} click={click} />}
    </div>
  )
}

const KINDS_TOOLTIP = 'Each kind\'s share of the aircraft noise here (Lden).\n'
  + 'Airliners: engines under the wings (A320, B737, E-Jets, wide-bodies).\n'
  + 'Regional and business jets: engines at the tail.\n'
  + 'Propeller aircraft: turboprops and light aircraft.\n'
  + 'Airport ground operations: taxiing and take-off rolls.'

const FLIGHTS_TOOLTIP = 'Estimated flights on an average day of the year. Nearby grid points count each airborne flight (ADS-B) once, at its loudest moment outdoors. Take-off rolls are included in airport ground operations.'

const PEAK_TOOLTIP = 'The flight\'s loudest moment here (LAmax)'

/** What flies over the point: the flights of a day by the peak level they reach here, and the
 *  helicopters among them. */
function FlightsByPeakTable({ events }: { events: AircraftEvents }) {
  const rows = aircraftEventRows(events)
  if (!rows.length) return lineRow(<HoverText title={FLIGHTS_TOOLTIP}>Flights ≥ 50 dB</HoverText>, 'none')
  return (
    <div>
      <table className="w-full">
        <caption className={`${CAPTION} pb-0.5 text-left`}>
          <HoverText title={FLIGHTS_TOOLTIP}>Flights a day</HoverText>
        </caption>
        <thead>
          <tr className={`${COLUMN_NAME} whitespace-nowrap [&_th]:pb-px [&_th]:align-bottom [&_th]:font-normal`}>
            <th scope="col" className="text-left"><HoverText title={PEAK_TOOLTIP}>Peak</HoverText></th>
            <th scope="col" className="pl-2 text-right">All</th>
            <th scope="col" className="pl-2 text-right"><HoverText title="Of them at night (23–07)">At night</HoverText></th>
            <th scope="col" className="pl-2 text-right"><HoverText title="Their mean height above the ground here">Height</HoverText><br />km</th>
            <th scope="col" className="w-full pl-2 text-left"><HoverText title="The most common type at the grid point contributing the most flights to this row">Type</HoverText></th>
          </tr>
        </thead>
        <tbody>
          {rows.map(row => (
            <tr key={row.peak} className="[&_td]:align-baseline">
              <td className="whitespace-nowrap">{row.peak}</td>
              <td className="pl-2 text-right text-foreground">{row.perDay}</td>
              <td className="pl-2 text-right text-foreground">{row.night}</td>
              <td className="pl-2 text-right text-foreground">{row.heightKm}</td>
              <td className="max-w-0 pl-2 text-foreground">
                {row.type && <FadingText><HoverText title={row.typeTitle}>{row.type}</HoverText></FadingText>}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
      {events.helicopters_per_day > 0 && lineRow('Helicopters ≥ 50 dB', `${fmtCount(events.helicopters_per_day)}/day`)}
      <a className={TEXT_LINK} href="/about/validation#loud-flights" target="_blank" rel="noopener">
        How accurate are the flight counts?
      </a>
    </div>
  )
}

export function AircraftLayerDetail({ received, alone, kinds, events, flights, onHighlightFlight }: {
  received: PeriodLevels
  /** The flights and ground operations alone, Nden (the final update's). */
  alone?: number | null
  kinds?: Partial<Record<AircraftKind, number>>
  events?: AircraftEvents
  flights: TopFlight[]
  onHighlightFlight: (key: string | null) => void
}) {
  const shares = aircraftKindShares(kinds ?? {})
  return (
    <div className={DETAIL}>
      {shares.length > 0 && (
        <DetailTable
          caption={<HoverText title={KINDS_TOOLTIP}>Breakdown</HoverText>}
          rows={shares.map(([label, share]) => [label, `${Math.round(100 * share)} %`])}
        />
      )}
      <LevelsTable received={received} alone={alone} />
      {events && <FlightsByPeakTable events={events} />}
      <TopFlightsTable flights={flights} onHighlightFlight={onHighlightFlight} />
    </div>
  )
}

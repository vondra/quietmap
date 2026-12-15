// An opened row's segments, the popup's second level (owner 2026-10-10): how all of its sound
// arrives in calm air (the share reaching the point over a free line of sight, over buildings or
// walls and over terrain, with what they take of it), then its loudest segments, loudest first,
// each opening to its sound path and its rays, a ray to the ground and walls under it. The
// segments are the computation's pieces: opening the section computes the same click again with
// the row's parts (`source=`), every piece of them, and the map draws the listed ones, the
// selected one's rays and the selected ray. That answer never replaces the click's own.
import { useEffect, useMemo, useRef, useState } from 'react'
import { usePopupState } from '../../../hooks/usePopupState'
import { streamPopup } from '../../../lib/popup-stream'
import type { DetailPosition } from '../../../lib/url-state'
import type { Contributor, PieceArrival, PopupPiece, SegmentFan } from '../../../types/noise'
import { fmtDbValue, fmtInt, fmtPercent, wholePercents } from '../../../utils/formatters'
import { HoverText } from '../../ui/hover-text'
import { partLabel } from '../labels'
import { Chevron, COLUMN_NAME, compassPoint, DetailTable, formatDist } from '../shared'
import { signed } from '../source/PathTable'
import { offsetM, segmentColors, segmentFan } from './fan'
import { SegmentDetail } from './SegmentDetail'

/** The answered click a row's segments are computed for, and the map they are drawn on. */
export interface SegmentsClick {
  /** The place answered, as the popup was asked for it: it is computed again with the row. */
  at: DetailPosition
  /** Where every level is computed: the clicked point, or a building's façade. */
  receiver: [number, number]
  /** Draws a row's segments on the map; null takes that row's away. */
  onFan: (source: string, fan: SegmentFan | null) => void
}

const ARRIVAL_ROWS: Record<PieceArrival['edges'][number]['edge'], string> = {
  open: 'Line of sight',
  buildings: 'Over buildings or walls',
  terrain: 'Over terrain',
}

const IN_CALM_AIR = 'The sound reaching the point by what it passes when the air is calm:\n'
  + 'nothing in the way, or the top of a building, wall or hill it bends over'
const SCREENING = 'What the buildings, walls and terrain in the way take of that sound'

/** How all of the row's sound arrives in calm air. */
function ArrivalTable({ arrival }: { arrival: PieceArrival }) {
  const percents = wholePercents(arrival.edges.map(edge => edge.share))
  return (
    <DetailTable
      head={[
        <HoverText title={IN_CALM_AIR}>In calm air</HoverText>,
        'Share',
        <HoverText title={SCREENING}>dB</HoverText>,
      ]}
      rows={arrival.edges.map((edge, k) => [ARRIVAL_ROWS[edge.edge], fmtPercent(percents[k]), signed(edge.screening_db)])}
    />
  )
}

/** A segment's line in the list: its colour on the map, its direction and distance from the point,
 *  the part of the row it belongs to (a row of several), and the Lden it delivers. */
function SegmentRow({ piece, color, part, open, onToggle, onHover }: {
  piece: PopupPiece
  color: string
  part: string | null
  open: boolean
  onToggle: () => void
  onHover: (hovered: boolean) => void
}) {
  const ray = piece.trace?.ray
  const [east, north] = ray ? offsetM(ray[1], ray[0]) : [0, 0]
  return (
    <button
      type="button"
      className={`col-span-3 grid grid-cols-subgrid items-baseline py-px text-left hover:bg-muted/40 ${open ? 'bg-muted/50' : ''}`}
      aria-expanded={open}
      onClick={onToggle}
      onMouseEnter={() => onHover(true)}
      onMouseLeave={() => onHover(false)}
    >
      <span className="truncate">
        <span style={{ color }}>●</span>
        <span className="ml-1 inline-block w-6">{ray ? compassPoint((Math.atan2(east, north) * 180) / Math.PI) : ''}</span>
        {formatDist(Math.round(piece.distance_m))}
        {part && <span className="ml-1.5">{part}</span>}
      </span>
      <span className="text-right text-foreground">{fmtDbValue(piece.received.lden)}</span>
      <Chevron open={open} />
    </button>
  )
}

/** The answer of the click computed with the row: its listed pieces and how all of it arrives. */
interface Segments {
  pieces: PopupPiece[]
  arrival: PieceArrival
}

export function SegmentsSection({ c, click }: { c: Contributor, click: SegmentsClick }) {
  const [open, setOpen] = usePopupState<boolean>(`segments:${c.id}`, false)
  const frameNext = useRef(false)
  // Asked for when first opened, and again when opened after a failure; an answer stays while the
  // row is open (0: not asked yet).
  const [attempt, setAttempt] = useState(open ? 1 : 0)
  useEffect(() => { if (open && attempt === 0) setAttempt(1) }, [open, attempt])
  const [segments, setSegments] = useState<Segments | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [opened, setOpened] = usePopupState<number | null>(`piece:${c.id}`, null)
  const [hovered, setHovered] = useState<number | null>(null)
  // The opened segment's opened and hovered ray.
  const [openedRay, setOpenedRay] = usePopupState<number | null>(`ray:${c.id}`, null)
  const [hoveredRay, setHoveredRay] = useState<number | null>(null)
  const parts = (c.parts?.map(part => part.id) ?? [c.id]).join(',')
  const { lat, lng, address } = click.at
  useEffect(() => {
    if (attempt === 0) return
    const controller = new AbortController()
    void streamPopup({ lat, lng, address }, controller.signal, {
      onUpdate: update => {
        if (!update.partial) setSegments({ pieces: update.pieces ?? [], arrival: update.arrival ?? { pieces: 0, edges: [] } })
      },
      // A failure after the final update makes that answer void too.
      onError: message => {
        setError(message)
        setSegments(null)
      },
    }, { source: parts.split(',') })
    return () => controller.abort()
  }, [attempt, lat, lng, address, parts])

  const { onFan } = click
  const [receiverLat, receiverLng] = segments?.arrival.facade?.receiver
    ?? segments?.pieces[0]?.trace?.ray?.[1]
    ?? click.receiver
  const selected = hovered ?? opened
  const selectedRay = selected === opened ? hoveredRay ?? openedRay : null
  const fan = useMemo(
    () => (open && segments?.pieces.length
      ? segmentFan(c.id, segments.pieces, [receiverLat, receiverLng], { selected, selectedRay, opened })
      : null),
    [open, segments, c.id, receiverLat, receiverLng, selected, selectedRay, opened],
  )
  useEffect(() => {
    // Only a fresh click asks the map to move; restored disclosures keep the shared camera.
    onFan(c.id, fan ? { ...fan, frame: frameNext.current } : null)
    if (fan || !open) frameNext.current = false
  }, [onFan, c.id, fan, open])
  useEffect(() => () => onFan(c.id, null), [onFan, c.id])

  const pieces = segments?.pieces ?? []
  const colors = segmentColors(pieces)
  const several = (c.parts?.length ?? 0) > 1
  return (
    <div data-testid="segments" className="space-y-2">
      {/* The chevron stands in the rows' chevron column, the numbers under the rows' shares. */}
      <div className="-mr-5">
        <button
          type="button"
          aria-expanded={open}
          className="flex w-full items-center justify-between py-0.5 text-left text-foreground hover:bg-muted/40"
          onClick={() => {
            const opening = !open
            frameNext.current = opening
            setOpen(opening)
            if (opening && (attempt === 0 || error)) {
              setError(null)
              setAttempt(attempt + 1)
            }
          }}
        >
          <span>Segments{segments ? ` (${fmtInt(segments.arrival.pieces)})` : ''}</span>
          <Chevron open={open} />
        </button>
      </div>
      {open && error && <div className="text-destructive">{error}</div>}
      {open && !segments && !error && <div className="animate-pulse">computing…</div>}
      {open && segments && (
        <>
          {segments.arrival.facade && (
            <div data-testid="segments-facade" className="text-muted-foreground">
              Loudest wall: facing {compassPoint(segments.arrival.facade.bearing_deg)}
            </div>
          )}
          {segments.arrival.edges.length > 0 && <ArrivalTable arrival={segments.arrival} />}
          {pieces.length > 0 && (
            <div className="-mr-5 grid grid-cols-[minmax(0,1fr)_auto_0.75rem] items-baseline gap-x-2">
              <span className={COLUMN_NAME}>
                {pieces.length < segments.arrival.pieces ? `${pieces.length} loudest` : 'Segment'}
              </span>
              <span className={`text-right ${COLUMN_NAME}`}>dB Lden</span>
              <span />
              {pieces.map((piece, index) => (
                <div key={index} className="contents">
                  <SegmentRow
                    piece={piece}
                    color={colors[index]}
                    part={several ? partLabel(c.source_type, piece.metadata, c.name) : null}
                    open={opened === index}
                    onToggle={() => {
                      frameNext.current = true
                      setOpened(opened === index ? null : index)
                      setOpenedRay(null)
                      setHoveredRay(null)
                    }}
                    onHover={on => setHovered(on ? index : null)}
                  />
                  {opened === index && (
                    <SegmentDetail
                      piece={piece}
                      index={index}
                      at={click.at}
                      parts={parts}
                      openedRay={openedRay}
                      onRayToggle={ray => setOpenedRay(openedRay === ray ? null : ray)}
                      onRayHover={setHoveredRay}
                    />
                  )}
                </div>
              ))}
            </div>
          )}
        </>
      )}
    </div>
  )
}

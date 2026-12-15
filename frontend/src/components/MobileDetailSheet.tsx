// The phone popup's bottom sheet, with a drag handle, a collapsed peek and the streamed answer.
import { lazy, Suspense, useEffect } from 'react'
import { useViewScroll } from '../hooks/useViewScroll'
import { useIsDesktop } from '../hooks/useIsDesktop'
import type { Metric } from '../lib/hm3-decoder'
import { X } from 'lucide-react'
import DetailSkeleton from './DetailSkeleton'
import StayHeader from './StayHeader'
import type { PopupUpdate, SegmentFan } from '../types/noise'
import type { Stay } from '../lib/stays'
import type { DetailPosition } from '../lib/url-state'
import { useSheetDrag } from '../hooks/useSheetDrag'
import { sheetHeightRef } from '../lib/sheet-height'
import { ICON_BUTTON } from './ui/button'

// Lazy popup body: see DetailCard.
const NoiseDetailContent = lazy(() => import('./NoiseDetailContent'))

// The handle above the sheet's body: the sheet's only control, a tap opens or collapses it and a
// swipe down closes it (owner 2026-11-17: "Tam má být jen ta čárka ... ten křížek vyhodit").
const SHEET_CHROME_PX = 28

/** How far from the viewport's top the opened sheet reaches at most: from the screen's bottom, its body
 *  is at most 40 % of the viewport less 16 px (the class below; owner 2026-11-17: "moc zakrývá tu
 *  mapu"), the handle over it. */
export function sheetTop(viewportHeight: number): number {
  return viewportHeight * 0.6 + 16 - SHEET_CHROME_PX
}

interface MobileDetailSheetProps {
  /** The quantity the popup leads with. */
  metric: Metric
  expanded: boolean
  onExpandedChange: (expanded: boolean) => void
  data: PopupUpdate | null
  // Same contract as DetailCard: the sheet springs open on click (position) with a skeleton and
  // redraws on every streamed update.
  position?: DetailPosition | null
  error?: string | null
  onClose: () => void
  onHighlight: (key: string | null) => void
  calculationOpen: boolean
  onCalculationToggle: () => void
  onFan: (source: string, fan: SegmentFan | null) => void
  /** The place to stay at the point, when its pin opened the popup: above the answer, in the peek. */
  stay: Stay | null
  stayMessage: string | null
}

export default function MobileDetailSheet({ metric, expanded, onExpandedChange: setExpanded, data, position, error, onClose, onHighlight, calculationOpen, onCalculationToggle, onFan, stay, stayMessage }: MobileDetailSheetProps) {
  const desktop = useIsDesktop()
  const scrollRef = useViewScroll('detail', !desktop)
  const sheet = useSheetDrag(onClose)
  // A fresh click opens the sheet in place, a swipe still sliding the last one away cancelled; the
  // streamed updates of one point keep whatever the visitor made of the sheet since.
  const { reset } = sheet
  useEffect(() => { if (position) reset() }, [position, reset])

  // Require an active position for ANY render: a late update after Close must not reopen the
  // sheet with stale data.
  if (!position) return null
  const showSkeleton = !data

  return (
    <div className="fixed bottom-0 left-0 right-0 z-[2000] md:hidden">
      <div
        ref={sheetHeightRef}
        data-testid="mobile-detail-sheet"
        className="relative bg-background rounded-t-xl shadow-2xl"
        style={sheet.style}
      >
        {/* A finger closes the sheet by its handle (owner 2026-11-17: no X on a phone); a mouse in a narrow
            window cannot swipe it and sees the X, as does a keyboard's focus; a screen reader reads it. */}
        <button type="button" onClick={onClose} aria-label="Close" className={`${ICON_BUTTON} absolute right-1.5 -top-0.5 z-10 pointer-coarse:not-focus-visible:sr-only`}>
          <X className="size-4" />
        </button>
        <div
          className="flex items-center justify-center cursor-grab"
          {...sheet.handle}
          onClick={() => setExpanded(!expanded)}
          style={{ height: SHEET_CHROME_PX, touchAction: 'none' }}
          role="button"
          aria-label={expanded ? 'Collapse' : 'Expand'}
        >
          <div className="w-10 h-1 bg-muted-foreground/30 rounded-full" />
        </div>

        {/* Collapsed = a peek at the top of the detail (place + level) under
            a fixed cap; the tap now reaches onClick, so this state is real
            (review 2026-09-10: `auto` let a tall detail grow on Collapse). */}
        {stay && <StayHeader stay={stay} />}
        {stayMessage && <p role="status" data-testid="stay-status" className="border-b border-border px-2.5 py-2 text-xs text-muted-foreground">{stayMessage}</p>}
        <div key={`${position.lat},${position.lng}`} ref={scrollRef} className={`pb-1 overflow-x-clip ${expanded ? 'overflow-y-auto max-h-[calc(40dvh-16px)]' : 'overflow-hidden max-h-24'}`}>
          {!desktop && (showSkeleton
            ? <DetailSkeleton position={position} error={error} />
            : <Suspense fallback={<DetailSkeleton position={position} error={error} />}>
                <NoiseDetailContent
                  metric={metric}
                  data={data}
                  place={position}
                  onHighlight={onHighlight}
                  calculationOpen={calculationOpen}
                  onCalculationToggle={onCalculationToggle}
                  onFan={onFan}
                />
              </Suspense>)}
        </div>
      </div>
    </div>
  )
}

// The phone popup's bottom sheet, with a drag handle, a collapsed peek and the streamed answer.
import { lazy, Suspense, useState, useEffect, useRef, useCallback } from 'react'
import { useViewScroll } from '../hooks/useViewScroll'
import { useIsDesktop } from '../hooks/useIsDesktop'
import type { Metric } from '../lib/hm3-decoder'
import { X } from 'lucide-react'
import DetailSkeleton from './DetailSkeleton'
import StayHeader from './StayHeader'
import type { PopupUpdate, SegmentFan } from '../types/noise'
import type { Stay } from '../lib/stays'
import type { DetailPosition } from '../lib/url-state'
import { resolveSheetTouchEnd } from '../lib/sheet-drag'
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
  const [dismissing, setDismissing] = useState(false)
  const [dragOffset, setDragOffset] = useState(0)
  const dragRef = useRef({ startY: 0, isDragging: false })
  // Pending swipe-dismiss `setTimeout` handle — cancelled on a fresh
  // click so a 300 ms swipe animation doesn't clear the user's new
  // selection.
  const dismissTimeoutRef = useRef<ReturnType<typeof setTimeout> | null>(null)

  // A fresh click opens the sheet expanded and resets a previous dismiss; the streamed updates of
  // one point keep whatever the visitor made of the sheet since.
  useEffect(() => {
    if (position) {
      setDismissing(false)
      setDragOffset(0)
      if (dismissTimeoutRef.current !== null) {
        clearTimeout(dismissTimeoutRef.current)
        dismissTimeoutRef.current = null
      }
    }
  }, [position])

  const onTouchStart = useCallback((e: React.TouchEvent) => {
    dragRef.current = { startY: e.touches[0].clientY, isDragging: true }
  }, [])

  const onTouchMove = useCallback((e: React.TouchEvent) => {
    if (!dragRef.current.isDragging) return
    const deltaY = e.touches[0].clientY - dragRef.current.startY
    if (deltaY > 0) setDragOffset(deltaY)
  }, [])

  const onTouchEnd = useCallback((e: React.TouchEvent) => {
    if (!dragRef.current.isDragging) return
    const { cancelClick, dismiss } = resolveSheetTouchEnd(e.changedTouches[0].clientY - dragRef.current.startY, e.currentTarget.parentElement!.offsetHeight)
    dragRef.current.isDragging = false
    if (cancelClick) {
      e.preventDefault()
      e.stopPropagation()
    }
    if (dismiss) {
      setDismissing(true)
      setDragOffset(0)
      dismissTimeoutRef.current = setTimeout(() => {
        dismissTimeoutRef.current = null
        onClose()
      }, 300)
    } else {
      setDragOffset(0)
    }
  }, [onClose])

  // Require an active position for ANY render: a late update after Close must not reopen the
  // sheet with stale data.
  if (!position) return null
  const showSkeleton = !data

  const transform = dismissing
    ? 'translateY(100%)'
    : dragOffset > 0
      ? `translateY(${dragOffset}px)`
      : undefined
  const transition = dragRef.current.isDragging ? 'none' : 'transform 0.3s ease-out'

  return (
    <div className="fixed bottom-0 left-0 right-0 z-[2000] md:hidden">
      <div
        ref={sheetHeightRef}
        data-testid="mobile-detail-sheet"
        className="relative bg-background rounded-t-xl shadow-2xl"
        style={{ transform, transition }}
      >
        {/* A finger closes the sheet by its handle (owner 2026-11-17: no X on a phone); a mouse in a narrow
            window cannot swipe it and sees the X, as does a keyboard's focus; a screen reader reads it. */}
        <button type="button" onClick={onClose} aria-label="Close" className={`${ICON_BUTTON} absolute right-1.5 -top-0.5 z-10 pointer-coarse:not-focus-visible:sr-only`}>
          <X className="size-4" />
        </button>
        <div
          className="flex items-center justify-center cursor-grab"
          onTouchStart={onTouchStart}
          onTouchMove={onTouchMove}
          onTouchEnd={onTouchEnd}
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

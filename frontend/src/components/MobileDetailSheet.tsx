// The phone popup's bottom sheet, with a drag handle, a collapsed peek and the streamed answer.
import { useEffect } from 'react'
import { useViewScroll } from '../hooks/useViewScroll'
import { useIsDesktop } from '../hooks/useIsDesktop'
import { X } from 'lucide-react'
import PopupAnswer, { type PopupProps } from './PopupAnswer'
import PopupStay from './PopupStay'
import { useSheetDrag } from '../hooks/useSheetDrag'
import { sheetHeightRef } from '../lib/sheet-height'
import { ICON_BUTTON } from './ui/button'

// The handle above the sheet's body: the sheet's only control, a tap opens or collapses it and a
// swipe down closes it (owner 2026-11-17: "Tam má být jen ta čárka ... ten křížek vyhodit").
const SHEET_CHROME_PX = 28

/** How far from the viewport's top the opened sheet reaches at most: from the screen's bottom, its body
 *  is at most 40 % of the viewport less 16 px (the class below; owner 2026-11-17: "moc zakrývá tu
 *  mapu"), the handle over it. */
export function sheetTop(viewportHeight: number): number {
  return viewportHeight * 0.6 + 16 - SHEET_CHROME_PX
}

// Same contract as DetailCard: the sheet springs open on click (place) with a skeleton and redraws on
// every streamed update; the place to stay, when its pin opened the popup, is above the answer, in the peek.
export default function MobileDetailSheet({ expanded, onExpandedChange: setExpanded, place, onClose, stay, stayMessage, ...answer }: PopupProps & {
  expanded: boolean
  onExpandedChange: (expanded: boolean) => void
}) {
  const desktop = useIsDesktop()
  const scrollRef = useViewScroll('detail', !desktop)
  const sheet = useSheetDrag(onClose)
  // A fresh click opens the sheet in place, a swipe still sliding the last one away cancelled; the
  // streamed updates of one point keep whatever the visitor made of the sheet since.
  const { reset } = sheet
  useEffect(() => { if (place) reset() }, [place, reset])

  // Require an active place for ANY render: a late update after Close must not reopen the
  // sheet with stale data.
  if (!place) return null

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
        <PopupStay stay={stay} message={stayMessage} />
        <div key={`${place.lat},${place.lng}`} ref={scrollRef} className={`pb-1 overflow-x-clip ${expanded ? 'overflow-y-auto max-h-[calc(40dvh-16px)]' : 'overflow-hidden max-h-24'}`}>
          {!desktop && <PopupAnswer {...answer} place={place} />}
        </div>
      </div>
    </div>
  )
}

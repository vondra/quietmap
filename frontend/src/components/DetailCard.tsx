// The desktop popup card: its head the place's loudness, the close beside it, then the place to stay
// whose pin opened it, and a skeleton from the click on, then the streamed answer, or the error.
import { useViewScroll } from '../hooks/useViewScroll'
import { useIsDesktop } from '../hooks/useIsDesktop'
import { X } from 'lucide-react'
import FloatingCard from './FloatingCard'
import PopupAnswer, { type PopupProps } from './PopupAnswer'
import PopupStay from './PopupStay'
import { ICON_BUTTON } from './ui/button'

// The place arrives at click time, before the first streamed update: the card opens at once with a
// skeleton and the coordinate.
export default function DetailCard({ place, onClose, stay, stayMessage, ...answer }: PopupProps) {
  const desktop = useIsDesktop()
  const scrollRef = useViewScroll('detail', desktop)

  // Require an active place for ANY render: a late update resolving after Close must never
  // reopen the card with stale content.
  if (!place) return null

  // max-h-[50dvh] keeps half the viewport for the map; with the calculation open the card takes
  // the rest of its column. The column's flex shrink (min-h-0) squeezes the card further on
  // short viewports. overflow-x-clip: nothing inside may pan sideways — a child wider than
  // the card used to drag the whole popup left on vertical scroll.
  return (
    <FloatingCard key={`${place.lat},${place.lng}`} className={`relative p-0 pointer-events-auto min-h-0 overflow-y-auto overflow-x-clip ${answer.calculationOpen ? '' : 'max-h-[50dvh]'}`} ref={scrollRef}>
      {/* The close button floats at the card's head, the loudness beside it, and stays in sight while
          the answer scrolls under it; a place is shared by its address (owner 2026-11-17). */}
      <div className="sticky top-0 z-10 float-right m-0.5 flex bg-card/90">
        <button onClick={onClose} className={`${ICON_BUTTON} pointer-coarse:size-11`} aria-label="Close">
          <X className="size-4 pointer-coarse:size-5" />
        </button>
      </div>
      <PopupStay stay={stay} message={stayMessage} />
      {desktop && <PopupAnswer {...answer} place={place} />}
    </FloatingCard>
  )
}

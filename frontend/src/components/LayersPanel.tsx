// The phone layer panel: a bottom sheet with a drag handle.
import { useViewScroll } from '../hooks/useViewScroll'
import { useIsDesktop } from '../hooks/useIsDesktop'
import LayerControlsBody, { type LayerControlsBodyProps } from './LayerControlsBody'
import { useSheetDrag } from '../hooks/useSheetDrag'
import { sheetHeightRef } from '../lib/sheet-height'

interface LayersPanelProps extends LayerControlsBodyProps {
  open: boolean
  onClose: () => void
}

export default function LayersPanel({ open, onClose, ...body }: LayersPanelProps) {
  const scrollRef = useViewScroll('layers', !useIsDesktop())
  const sheet = useSheetDrag(onClose, open)
  if (!open) return null

  // Only the body scrolls, in an inner div — never the fixed + transformed
  // sheet itself: once that sheet's content overflowed, Chrome stopped
  // painting the WebGL map behind it — a white map (audit 2026-09-06). The
  // handle stays pinned above the scroller, like ControlCard's header.
  return (
    <div
      ref={sheetHeightRef}
      className="fixed z-[1002] bg-background shadow-xl border border-border bottom-0 left-0 right-0 rounded-t-xl"
      style={sheet.style}
    >
      <div
        className="flex justify-center py-3 cursor-grab"
        {...sheet.handle}
        onClick={sheet.dismiss}
        style={{ touchAction: 'none' }}
        role="button"
        aria-label="Drag to close"
      >
        <div className="w-10 h-1 bg-muted-foreground/30 rounded-full" />
      </div>

      <div data-testid="layers-scroll" ref={scrollRef} className="max-h-[60dvh] overflow-y-auto px-4 pb-3 [scrollbar-gutter:stable] scroll-py-1.5">
        <LayerControlsBody {...body} dividerSpacing="comfortable" />
      </div>
    </div>
  )
}

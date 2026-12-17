// A phone sheet's handle: the sheet follows a finger down it, and a long enough drag slides it away
// before it is closed (lib/sheet-drag.ts tells a tap from a drag).
import { useCallback, useEffect, useRef, useState, type TouchEvent } from 'react'
import { resolveSheetTouchEnd } from '../lib/sheet-drag'

/** The sheet's slide out before `onDismissed` closes it. */
const DISMISS_SLIDE_MS = 300

/** `shown`, what the sheet shows: when it changes (a new place, the sheet closed or hidden by another way),
 *  the sheet is back in place, a finger on its handle no longer drags it, and a slide out under way ends
 *  without closing anything. */
export function useSheetDrag(onDismissed: () => void, shown: unknown) {
  const [dismissing, setDismissing] = useState(false)
  const [dragOffset, setDragOffset] = useState(0)
  const drag = useRef({ startY: 0, isDragging: false })
  const dismissTimer = useRef<ReturnType<typeof setTimeout> | null>(null)

  useEffect(() => {
    setDismissing(false)
    setDragOffset(0)
    drag.current.isDragging = false
    // Also as the sheet goes: a slide under way closes nothing after it.
    return () => {
      if (dismissTimer.current !== null) clearTimeout(dismissTimer.current)
      dismissTimer.current = null
    }
  }, [shown])

  const dismiss = useCallback(() => {
    // Once: a second close as the sheet slides would outlive what it closes.
    if (dismissTimer.current !== null) return
    setDismissing(true)
    // What the sheet shows then changes, which puts it back in place (the effect above).
    dismissTimer.current = setTimeout(() => {
      dismissTimer.current = null
      onDismissed()
    }, DISMISS_SLIDE_MS)
  }, [onDismissed])

  const onTouchStart = useCallback((event: TouchEvent) => {
    if (dismissTimer.current === null) drag.current = { startY: event.touches[0].clientY, isDragging: true }
  }, [])
  const onTouchMove = useCallback((event: TouchEvent) => {
    if (!drag.current.isDragging) return
    const deltaY = event.touches[0].clientY - drag.current.startY
    if (deltaY > 0) setDragOffset(deltaY)
  }, [])
  const onTouchEnd = useCallback((event: TouchEvent) => {
    if (!drag.current.isDragging) return
    // The handle's parent is the sheet.
    const { cancelClick, dismiss: dismissed } = resolveSheetTouchEnd(
      event.changedTouches[0].clientY - drag.current.startY, event.currentTarget.parentElement!.offsetHeight)
    drag.current.isDragging = false
    if (cancelClick) {
      event.preventDefault()
      event.stopPropagation()
    }
    if (dismissed) dismiss()
    else setDragOffset(0)
  }, [dismiss])
  // The system took the touch (a call, a gesture of its own): the sheet goes back.
  const onTouchCancel = useCallback(() => {
    drag.current.isDragging = false
    setDragOffset(0)
  }, [])

  const style = {
    transform: dismissing ? 'translateY(100%)' : dragOffset > 0 ? `translateY(${dragOffset}px)` : undefined,
    transition: drag.current.isDragging ? 'none' : `transform ${DISMISS_SLIDE_MS / 1000}s ease-out`,
  }
  return { handle: { onTouchStart, onTouchMove, onTouchEnd, onTouchCancel }, style, dismiss, sliding: dismissing }
}

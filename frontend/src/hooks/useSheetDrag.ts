// A phone sheet's handle: the sheet follows a finger down it, and a long enough drag slides it away
// before it is closed (lib/sheet-drag.ts tells a tap from a drag).
import { useCallback, useRef, useState, type TouchEvent } from 'react'
import { resolveSheetTouchEnd } from '../lib/sheet-drag'

/** The sheet's slide out before `onDismissed` closes it. */
const DISMISS_SLIDE_MS = 300

export function useSheetDrag(onDismissed: () => void) {
  const [dismissing, setDismissing] = useState(false)
  const [dragOffset, setDragOffset] = useState(0)
  const drag = useRef({ startY: 0, isDragging: false })
  const dismissTimer = useRef<ReturnType<typeof setTimeout> | null>(null)

  /** Back in place at once, a slide out under way cancelled (a new place opened meanwhile). */
  const reset = useCallback(() => {
    setDismissing(false)
    setDragOffset(0)
    if (dismissTimer.current !== null) clearTimeout(dismissTimer.current)
    dismissTimer.current = null
  }, [])

  const dismiss = useCallback(() => {
    // Once: a second swipe as the sheet slides would leave the first's close to shut the next place.
    if (dismissTimer.current !== null) return
    setDismissing(true)
    setDragOffset(0)
    dismissTimer.current = setTimeout(() => {
      dismissTimer.current = null
      onDismissed()
      setDismissing(false)
    }, DISMISS_SLIDE_MS)
  }, [onDismissed])

  const onTouchStart = useCallback((event: TouchEvent) => {
    drag.current = { startY: event.touches[0].clientY, isDragging: true }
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

  const style = {
    transform: dismissing ? 'translateY(100%)' : dragOffset > 0 ? `translateY(${dragOffset}px)` : undefined,
    transition: drag.current.isDragging ? 'none' : `transform ${DISMISS_SLIDE_MS / 1000}s ease-out`,
  }
  return { handle: { onTouchStart, onTouchMove, onTouchEnd }, style, dismiss, reset }
}

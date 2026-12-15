// HoverText: a label with a dotted underline whose monospace tip opens on hover (a desktop) or a tap
// (a touch screen), above the label when there is room, kept inside the viewport.
import { useState, useRef, useEffect, useLayoutEffect, useCallback, type ReactNode } from 'react'
import { createPortal } from 'react-dom'

/** The tip's least distance from the viewport's edges and from its label. */
const EDGE_PX = 8
/** A pointer leaving the label closes the tip after this, so it can cross the gap to a tip's link. */
const CLOSE_DELAY_MS = 120

/** Where the tip stands: centred over its label, below it where the top has no room. */
function tipPosition(label: DOMRect, tip: DOMRect): { left: number; top: number } {
  const left = Math.max(EDGE_PX, Math.min(label.left + label.width / 2 - tip.width / 2, window.innerWidth - tip.width - EDGE_PX))
  let top = label.top - tip.height - EDGE_PX
  if (top < EDGE_PX) top = label.bottom + EDGE_PX
  if (top + tip.height > window.innerHeight - EDGE_PX) top = Math.max(EDGE_PX, window.innerHeight - tip.height - EDGE_PX)
  return { left, top }
}

/** `title` is shown as preformatted text, so column-aligned tables line up. `howToRead` names the
 *  About section that explains the label: the tip ends with a link to it, opened in a new tab so the
 *  popup stays, and the tip then takes the pointer and stays open while hovered. */
export function HoverText({ title, children, howToRead }: { title: string; children: ReactNode; howToRead?: string }) {
  const labelRef = useRef<HTMLSpanElement>(null)
  const tipRef = useRef<HTMLDivElement>(null)
  // Placed once measured: drawn first unseen, then where it fits.
  const [position, setPosition] = useState<{ left: number; top: number; placed: boolean } | null>(null)
  const closeTimer = useRef<number | null>(null)

  const cancelHide = useCallback(() => {
    if (closeTimer.current !== null) window.clearTimeout(closeTimer.current)
    closeTimer.current = null
  }, [])
  const hide = useCallback(() => {
    cancelHide()
    setPosition(null)
  }, [cancelHide])
  const show = useCallback(() => {
    cancelHide()
    setPosition({ left: -9999, top: -9999, placed: false })
  }, [cancelHide])
  const scheduleHide = useCallback(() => {
    cancelHide()
    closeTimer.current = window.setTimeout(hide, CLOSE_DELAY_MS)
  }, [cancelHide, hide])
  const open = position !== null

  // A close still scheduled must not land on an unmounted label (the popup closed under the pointer).
  useEffect(() => cancelHide, [cancelHide])

  const place = useCallback(() => {
    if (!labelRef.current || !tipRef.current) return
    setPosition({ ...tipPosition(labelRef.current.getBoundingClientRect(), tipRef.current.getBoundingClientRect()), placed: true })
  }, [])
  useLayoutEffect(() => { if (open) place() }, [open, place])

  // Open, it follows its label through scrolls and resizes, and closes at a press elsewhere or Escape.
  useEffect(() => {
    if (!open) return
    const onPointer = (event: PointerEvent) => {
      const target = event.target as Node
      if (!labelRef.current?.contains(target) && !tipRef.current?.contains(target)) hide()
    }
    const onKey = (event: KeyboardEvent) => { if (event.key === 'Escape') hide() }
    document.addEventListener('pointerdown', onPointer)
    document.addEventListener('keydown', onKey)
    window.addEventListener('scroll', place, true)
    window.addEventListener('resize', place)
    return () => {
      document.removeEventListener('pointerdown', onPointer)
      document.removeEventListener('keydown', onKey)
      window.removeEventListener('scroll', place, true)
      window.removeEventListener('resize', place)
    }
  }, [open, hide, place])

  return (
    <>
      <span
        ref={labelRef}
        className="cursor-help underline decoration-dotted decoration-muted-foreground/40 underline-offset-2"
        onPointerEnter={event => { if (event.pointerType !== 'touch') show() }}
        onPointerLeave={event => { if (event.pointerType !== 'touch') scheduleHide() }}
        onClick={event => {
          event.stopPropagation()
          if (open) hide()
          else show()
        }}
      >
        {children}
      </span>
      {position && createPortal(
        <div
          ref={tipRef}
          role="tooltip"
          onMouseEnter={howToRead ? cancelHide : undefined}
          onMouseLeave={howToRead ? scheduleHide : undefined}
          style={{
            position: 'fixed',
            left: position.left,
            top: position.top,
            zIndex: 9999,
            pointerEvents: howToRead ? 'auto' : 'none',
            opacity: position.placed ? 1 : 0,
            // 34 rem fits a long provenance line ("Polish Trains unified GTFS (Kuranowski/PKP PLK)
            // (2025) · CC-BY-4.0", about 490 px at 11 px monospace) without wrapping.
            maxWidth: 'min(34rem, calc(100vw - 16px))',
            maxHeight: 'calc(100dvh - 16px)',
            overflow: 'auto',
          }}
          className="rounded-md bg-zinc-900/95 text-zinc-50 border border-zinc-700/60 shadow-xl px-3 py-2"
        >
          <pre className="font-mono text-[11px] leading-snug m-0" style={{ whiteSpace: 'pre-wrap', overflowWrap: 'break-word' }}>{title}</pre>
          {howToRead && (
            <a href={howToRead} target="_blank" rel="noopener"
              className="mt-1 inline-block font-mono text-[11px] text-sky-300 underline underline-offset-2">
              How to read it
            </a>
          )}
        </div>,
        document.body,
      )}
    </>
  )
}

// HoverText: the popup's monospace tooltip, on hover (desktop) or tap (touch).
import { useState, useRef, useEffect, useLayoutEffect, useCallback, useId, type ReactNode } from "react"
import { createPortal } from "react-dom"

/**
 * HoverText — minimal monospace tooltip with portal escape and viewport clamping.
 *
 * Renders inline trigger (cursor-help + dotted underline). On hover (desktop)
 * or tap (touch) opens a small dark popup containing `title` rendered as
 * `<pre className="font-mono">` so column-aligned tables (padded with spaces
 * and box-drawing separators) line up perfectly.
 *
 * Position: prefers above the trigger, centred horizontally. After mount the
 * popup is measured with `useLayoutEffect` and clamped to the viewport
 * (horizontal: shift to fit; vertical: flip below if no room above).
 *
 * Touch: tap to toggle, tap outside to dismiss. Desktop: hover to open,
 * mouse-leave with small delay to close. ESC also dismisses.
 *
 * `howToRead` names the About section that explains the label: the tooltip
 * ends with a link "How to read it" to it, opened in a new tab so the noise
 * popup stays as it is, and then takes the pointer, staying open while hovered.
 */
export function HoverText({
  title,
  children,
  className,
  focusable = false,
  howToRead,
}: {
  title: string
  children: ReactNode
  className?: string
  focusable?: boolean
  howToRead?: string
}) {
  const triggerRef = useRef<HTMLSpanElement>(null)
  const tooltipRef = useRef<HTMLDivElement>(null)
  const descriptionId = useId()
  const [open, setOpen] = useState(false)
  const [pos, setPos] = useState<{ left: number; top: number; ready: boolean } | null>(null)
  const closeTimer = useRef<number | null>(null)

  const cancelHide = useCallback(() => {
    if (closeTimer.current !== null) {
      window.clearTimeout(closeTimer.current)
      closeTimer.current = null
    }
  }, [])

  const show = useCallback(() => {
    cancelHide()
    // Render off-screen first; useLayoutEffect will measure and place it.
    setPos({ left: -9999, top: -9999, ready: false })
    setOpen(true)
  }, [cancelHide])

  const scheduleHide = useCallback(() => {
    if (closeTimer.current !== null) window.clearTimeout(closeTimer.current)
    closeTimer.current = window.setTimeout(() => {
      setOpen(false)
      setPos(null)
      closeTimer.current = null
    }, 120)
  }, [])

  // Cancel any pending close on unmount so the 120 ms delayed setState
  // never fires on a torn-down component (fast popup close while hover is
  // scheduled to hide).
  useEffect(() => () => {
    if (closeTimer.current !== null) window.clearTimeout(closeTimer.current)
  }, [])

  // Measure tooltip after first render, place it correctly inside viewport.
  useLayoutEffect(() => {
    if (!open || !triggerRef.current || !tooltipRef.current) return
    const trigger = triggerRef.current.getBoundingClientRect()
    const tip = tooltipRef.current.getBoundingClientRect()
    const pad = 8

    // Horizontal: centre on trigger, clamp to viewport.
    let left = trigger.left + trigger.width / 2 - tip.width / 2
    left = Math.max(pad, Math.min(left, window.innerWidth - tip.width - pad))

    // Vertical: prefer above, flip below if no room.
    let top = trigger.top - tip.height - pad
    if (top < pad) top = trigger.bottom + pad
    // If still off bottom (very tall tooltip on small viewport), clamp to top.
    if (top + tip.height > window.innerHeight - pad) {
      top = Math.max(pad, window.innerHeight - tip.height - pad)
    }

    setPos({ left, top, ready: true })
  }, [open])

  // Tap outside / Esc dismiss
  useEffect(() => {
    if (!open) return
    function onPointer(e: PointerEvent) {
      if (triggerRef.current?.contains(e.target as Node)) return
      if (tooltipRef.current?.contains(e.target as Node)) return
      setOpen(false)
      setPos(null)
    }
    function onKey(e: KeyboardEvent) {
      if (e.key === "Escape") {
        setOpen(false)
        setPos(null)
      }
    }
    document.addEventListener("pointerdown", onPointer)
    document.addEventListener("keydown", onKey)
    return () => {
      document.removeEventListener("pointerdown", onPointer)
      document.removeEventListener("keydown", onKey)
    }
  }, [open])

  // Reposition on scroll / resize while open
  useEffect(() => {
    if (!open) return
    const handler = () => {
      if (!triggerRef.current || !tooltipRef.current) return
      const trigger = triggerRef.current.getBoundingClientRect()
      const tip = tooltipRef.current.getBoundingClientRect()
      const pad = 8
      let left = trigger.left + trigger.width / 2 - tip.width / 2
      left = Math.max(pad, Math.min(left, window.innerWidth - tip.width - pad))
      let top = trigger.top - tip.height - pad
      if (top < pad) top = trigger.bottom + pad
      if (top + tip.height > window.innerHeight - pad) {
        top = Math.max(pad, window.innerHeight - tip.height - pad)
      }
      setPos({ left, top, ready: true })
    }
    window.addEventListener("scroll", handler, true)
    window.addEventListener("resize", handler)
    return () => {
      window.removeEventListener("scroll", handler, true)
      window.removeEventListener("resize", handler)
    }
  }, [open])

  return (
    <>
      <span
        ref={triggerRef}
        role={focusable ? "button" : undefined}
        tabIndex={focusable ? 0 : undefined}
        aria-expanded={focusable ? open : undefined}
        aria-describedby={focusable ? descriptionId : undefined}
        className={`cursor-help underline decoration-dotted decoration-muted-foreground/40 underline-offset-2 ${className ?? ""}`}
        onPointerEnter={e => { if (e.pointerType !== "touch") show() }}
        onPointerLeave={e => { if (e.pointerType !== "touch") scheduleHide() }}
        onFocus={focusable ? show : undefined}
        onBlur={focusable ? scheduleHide : undefined}
        onKeyDown={focusable ? (e) => {
          if (e.key !== "Enter" && e.key !== " ") return
          e.preventDefault()
          e.stopPropagation()
          if (open) {
            setOpen(false)
            setPos(null)
          } else {
            show()
          }
        } : undefined}
        onClick={(e) => {
          e.stopPropagation()
          if (open) {
            setOpen(false)
            setPos(null)
          } else {
            show()
          }
        }}
      >
        {children}
        {focusable && <span id={descriptionId} className="sr-only">{title}</span>}
      </span>
      {open && pos && createPortal(
        <div
          ref={tooltipRef}
          role="tooltip"
          onMouseEnter={howToRead ? cancelHide : undefined}
          onMouseLeave={howToRead ? scheduleHide : undefined}
          style={{
            position: "fixed",
            left: pos.left,
            top: pos.top,
            zIndex: 9999,
            pointerEvents: howToRead ? "auto" : "none",
            opacity: pos.ready ? 1 : 0,
            // 34 rem (~544 px) comfortably fits long provenance lines like
            // "Polish Trains unified GTFS (Kuranowski/PKP PLK) (2025) · CC-BY-4.0"
            // (~74 chars at 11 px monospace ≈ 490 px) without wrapping.
            maxWidth: "min(34rem, calc(100vw - 16px))",
            maxHeight: `calc(100dvh - 16px)`,
            overflow: "auto",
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

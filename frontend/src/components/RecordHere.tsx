// What /?record leaves under the search field on a touch screen until a place is open (lib/record-here.ts):
// one control. While the phone is asked where it stands, and when a tap may ask it again (a browser that
// asks its visitor only in a tap, a position that did not come or came coarser than a street block), the
// button that asks; when the browser does not tell, the way to the phone's own browser, which may. Only a
// page that came by that way already, or whose browser is the phone's own, says the one sentence left:
// where to allow it. The place then opens with its microphone in its row (PlaceMedia). How an ask ended is
// said to a screen reader, and the focus follows the control to what replaced it; so it does from the
// microphone to the way out its refusal shows.
import { useEffect, useRef, useSyncExternalStore, type ReactNode } from 'react'
import { ExternalLink, LocateFixed } from 'lucide-react'
import { HANDED_OVER, realBrowser } from '../lib/real-browser'
import { MICROPHONE_ID, forgetWord, recordHere, tabKeeps, type Standing } from '../lib/record-here'

/** A row of the search field's card: its icon where its places' rows have theirs, a touch screen's height. */
const ROW = 'flex min-h-11 w-full items-center gap-2 px-3 text-left text-sm font-medium text-foreground hover:bg-accent'
const KEPT = 'quietmap.handed-over'

/** The phone's own browser to offer: none on a page it opened already, which the address's mark tells;
 *  the mark is kept for the tab, through a reload, and leaves the address, which may be copied. */
const wayOut = (() => {
  const handedOver = new URLSearchParams(window.location.search).has(HANDED_OVER) || tabKeeps.get(KEPT) !== null
  // Where the tab cannot keep it, the mark stays in the address, for a reload.
  if (handedOver && tabKeeps.set(KEPT, '1')) forgetWord(HANDED_OVER)
  return handedOver ? null : realBrowser(navigator.userAgent)
})()

/** Opens this page, as its address stands at the tap, in the phone's own browser, and names what works
 *  there and not here (`gives`: the owner, 17 December 2026: people in an app's browser do not know what
 *  they miss); where there is no browser to offer, `children`, which say what went wrong: beside the way
 *  out they are said to a screen reader only. `focused`, the link takes the focus as it comes, after a tap
 *  that it answers. */
export function OpenInRealBrowser({ gives, className = ROW, focused = false, children }: { gives: string, className?: string, focused?: boolean, children: ReactNode }) {
  const link = useRef<HTMLAnchorElement>(null)
  useEffect(() => {
    if (focused) link.current?.focus()
  }, [focused])
  if (!wayOut) return children
  const address = () => wayOut.opens(window.location.href, recordHere.atThePhonesPlace())
  return (
    <>
      <div className="sr-only">{children}</div>
      <a ref={link} className={className} href={address()} onClick={event => { event.currentTarget.href = address() }}>
        <ExternalLink className="size-4 shrink-0" aria-hidden="true" />
        Open in {wayOut.name} {gives}
      </a>
    </>
  )
}

const ROW_ID = 'record-here'
// The focus on the row's button goes with it: to the link the button became, or to the microphone of the
// place that opened. The search field draws the row anew as a place opens, which drops the focus, so it is
// remembered from the fix on.
let focusFollows = false
recordHere.subscribe(() => {
  const { wish, said } = recordHere.standing()
  if (said !== 'found') focusFollows = false
  focusFollows ||= Boolean(document.querySelector(`[data-testid="${ROW_ID}"]`)?.contains(document.activeElement))
  if (!focusFollows || wish === 'asking' || wish === 'ask') return
  focusFollows = false
  requestAnimationFrame(() => (wish ? document.querySelector<HTMLElement>(`[data-testid="${ROW_ID}"] a`) : document.getElementById(MICROPHONE_ID))?.focus())
})

const SAID: Record<NonNullable<Standing['said']>, string> = {
  found: 'The place where you stand is open.',
  'not found': 'Your position was not found. Open your place on the map.',
}

/** How the last ask for the phone's position ended, for a screen reader: outside what is drawn anew as a
 *  place opens, where a status made with its words in it is not read. */
export function WhereStandingSaid() {
  const { said } = useSyncExternalStore(recordHere.subscribe, recordHere.standing)
  return <p data-testid="where-standing-said" role="status" className="sr-only">{said && SAID[said]}</p>
}

export default function RecordHere() {
  const { wish } = useSyncExternalStore(recordHere.subscribe, recordHere.standing)
  if (!wish) return null
  return (
    <div data-testid={ROW_ID} className="border-t border-border">
      {wish === 'refused' ? (
        <OpenInRealBrowser gives="for location and recording">
          <p role="alert" className="px-3 py-2 text-sm text-destructive">The position is not allowed for the map: allow it in the browser's settings.</p>
        </OpenInRealBrowser>
      ) : (
        <button className={ROW} onClick={recordHere.ask}>
          {/* The locate button's blue while the phone is asked. */}
          <LocateFixed className={`size-4 shrink-0 ${wish === 'asking' ? 'animate-pulse text-[#1565c0] dark:text-[#64b5f6]' : ''}`} aria-hidden="true" />
          Use my location
        </button>
      )}
    </div>
  )
}

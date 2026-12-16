// What /?record leaves under the search field on a touch screen until a place is open (lib/record-here.ts):
// one control, no sentence. While the phone is asked where it stands, and when a tap may ask it again (a
// browser that asks its visitor only in a tap, a position that did not come or came coarser than a street
// block), the button that asks; when the browser does not tell, the way to the phone's own browser, which
// may (OpenInRealBrowser). The place then opens with its microphone in its row (PlaceMedia).
import { useSyncExternalStore } from 'react'
import { ExternalLink, LocateFixed } from 'lucide-react'
import { realBrowser } from '../lib/real-browser'
import { recordHere } from '../lib/record-here'

/** A row of the search field's card: its icon where its places' rows have theirs, a touch screen's height. */
const ROW = 'flex min-h-11 w-full items-center gap-2 px-3 text-left text-sm font-medium text-foreground hover:bg-accent'

/** Opens this page, as its address stands at the tap, in the phone's own browser; nothing where the page
 *  knows no way there. */
export function OpenInRealBrowser({ className = ROW }: { className?: string }) {
  const browser = realBrowser(navigator.userAgent)
  if (!browser) return null
  return (
    <a className={className} href={browser.opens(window.location.href)} onClick={event => { event.currentTarget.href = browser.opens(window.location.href) }}>
      <ExternalLink className="size-4 shrink-0" aria-hidden="true" />
      Open in {browser.name}
    </a>
  )
}

export default function RecordHere({ onAsk }: {
  /** Asks the phone where it stands; called in the tap. */
  onAsk: () => void
}) {
  const wish = useSyncExternalStore(recordHere.subscribe, recordHere.wish)
  // Refused where the page knows no other browser, the map is left as any visitor's: a place opened on
  // it has the microphone.
  if (!wish || (wish === 'refused' && !realBrowser(navigator.userAgent))) return null
  return (
    <div data-testid="record-here" className="border-t border-border">
      {wish === 'refused' ? <OpenInRealBrowser /> : (
        <button className={ROW} aria-busy={wish === 'asking'} onClick={onAsk}>
          {/* The locate button's blue while the phone is asked. */}
          <LocateFixed className={`size-4 shrink-0 ${wish === 'asking' ? 'animate-pulse text-[#1565c0] dark:text-[#64b5f6]' : ''}`} aria-hidden="true" />
          Use my location
        </button>
      )}
    </div>
  )
}

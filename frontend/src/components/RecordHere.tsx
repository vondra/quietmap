// The page opened to record where the visitor stands (lib/record-here.ts), as the map added to a phone's
// home screen opens, on a touch screen, under the search field: it finds the phone's position and opens the
// place there, whose row's microphone records at a tap (PlaceMedia). While it looks, and when a position is
// refused or coarser than a street block, it says so, closable, and the map stays as it is for the
// visitor's own place. A desktop opens the address as any.
import { useEffect, useSyncExternalStore } from 'react'
import { X } from 'lucide-react'
import type { MediaKeeper } from '../lib/media-keeper'
import { samePlace } from '../lib/place-rules'
import { recordHere } from '../lib/record-here'
import type { Position } from '../lib/url-state'
import { ICON_BUTTON } from './ui/button'

export default function RecordHere({ media, onOpen }: {
  media: MediaKeeper
  /** Opens the place at `at`, as a search's result; the same function at each render. */
  onOpen: (at: Position) => void
}) {
  const { wanted, found } = useSyncExternalStore(recordHere.subscribe, recordHere.state)
  const { place } = useSyncExternalStore(media.subscribe, media.shown)
  useEffect(() => {
    if (wanted) recordHere.locate(onOpen)
  }, [wanted, onOpen])
  const opened = Boolean(found && !('problem' in found) && place && samePlace(place, found.at))
  // Done once the place where the phone stands is open: a place the visitor opens later is theirs.
  useEffect(() => {
    if (opened) recordHere.close()
  }, [opened])

  if (!wanted || opened) return null
  const problem = found && 'problem' in found ? found.problem : null
  // A problem is told until the visitor opens a place of their own.
  if (problem && place) return null
  // Closable while it looks too: a flight to the place that the visitor's drag ended opens no place.
  return (
    <div data-testid="record-here" className="flex items-start gap-2 border-t border-border px-3 py-2 text-sm text-muted-foreground">
      {problem ? <p role="alert" className="flex-1 text-foreground">{problem}</p> : <p role="status" className="flex-1">Finding where you stand…</p>}
      <button aria-label="Close" className={ICON_BUTTON} onClick={recordHere.close}><X className="size-4" /></button>
    </div>
  )
}

// The page opened to record where the visitor stands (lib/record-here.ts), on a touch screen, under the
// search field: signed in, it finds the phone's position, opens the place there and shows how to hold
// the phone with one large button, whose tap records 30 s there, kept as every take (lib/media-keeper.ts);
// signed out, it leads to the sign-in, which returns to the address; a position refused or too coarse is
// said, and the map stays as it is for the place's own microphone. A desktop opens the address as any.
import { useEffect, useState, useSyncExternalStore } from 'react'
import { X } from 'lucide-react'
import { rememberSignInReturn } from '../lib/account'
import type { MediaKeeper } from '../lib/media-keeper'
import { samePlace } from '../lib/place-rules'
import { isSignedIn, type AccountState } from '../lib/places-keeper'
import { OPENED_TO_RECORD_HERE, RECORD_HERE_ADDRESS, RECORD_HERE_S, findPosition } from '../lib/record-here'
import type { Position } from '../lib/url-state'
import { HowToRecord } from './PlaceMedia'
import { ICON_BUTTON, LARGE_PRIMARY_BUTTON, PRIMARY_BUTTON } from './ui/button'

const CARD = 'flex gap-2 border-t border-border px-3 py-2 text-sm text-muted-foreground'

export default function RecordHere({ account, media, onOpen, onSignIn }: {
  account: AccountState
  media: MediaKeeper
  /** Opens the place at `at`, as a search's result; the same function at each render. */
  onOpen: (at: Position) => void
  onSignIn: () => void
}) {
  // Until the take starts or the visitor closes what was told.
  const [wanted, setWanted] = useState(() => OPENED_TO_RECORD_HERE && window.matchMedia('(pointer: coarse)').matches)
  const [found, setFound] = useState<{ at: Position } | { problem: string } | null>(null)
  const shown = useSyncExternalStore(media.subscribe, media.shown)
  const locating = wanted && isSignedIn(account) && found === null
  useEffect(() => {
    if (!locating) return
    let current = true
    void findPosition().then(answer => {
      if (!current) return
      setFound(answer)
      if ('at' in answer) onOpen(answer.at)
    })
    return () => { current = false }
  }, [locating, onOpen])

  if (!wanted || account === 'unknown' || account === 'unavailable') return null
  if (!isSignedIn(account)) {
    return (
      <div data-testid="record-here" className={`${CARD} flex-col`}>
        <p className="text-foreground">Sign in to record the sound where you stand.</p>
        <div>
          <button className={PRIMARY_BUTTON} onClick={() => { rememberSignInReturn(RECORD_HERE_ADDRESS); onSignIn() }}>Sign in</button>
        </div>
      </div>
    )
  }
  // Told until the visitor opens a place of their own.
  if (found && 'problem' in found) {
    return shown.place ? null : (
      <div data-testid="record-here" className={`${CARD} items-start`}>
        <p role="alert" className="flex-1 text-foreground">{found.problem}</p>
        <button aria-label="Close" className={ICON_BUTTON} onClick={() => setWanted(false)}><X className="size-4" /></button>
      </div>
    )
  }
  if (!found || !shown.place || !samePlace(shown.place, found.at)) return <p data-testid="record-here" role="status" className={CARD}>Finding where you stand…</p>
  return (
    <div data-testid="record-here" className={`${CARD} flex-col`}>
      <HowToRecord length={`It records ${RECORD_HERE_S} seconds`} />
      {/* A browser starts a microphone only in a tap: this is the one. */}
      <button
        className={LARGE_PRIMARY_BUTTON}
        onClick={() => {
          media.record(RECORD_HERE_S)
          setWanted(false)
        }}
      >
        Record here
      </button>
    </div>
  )
}

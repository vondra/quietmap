// The page opened to record where the visitor stands (lib/record-here.ts), on a touch screen, under the
// search field: signed in, it finds the phone's position, opens the place there and shows how to hold
// the phone with one large button, whose tap records 30 s there, kept as every take (lib/media-keeper.ts);
// signed out, it leads to the sign-in, which returns to the address; a position refused or coarser than
// a street block is said, and the map stays as it is for the place's own microphone. A desktop opens the address as any.
import { useEffect, useSyncExternalStore } from 'react'
import { X } from 'lucide-react'
import { rememberSignInReturn } from '../lib/account'
import type { MediaKeeper } from '../lib/media-keeper'
import { SAME_PLACE_M, samePlace } from '../lib/place-rules'
import { isSignedIn, type AccountState } from '../lib/places-keeper'
import { RECORD_HERE_ADDRESS, RECORD_HERE_S, recordHere } from '../lib/record-here'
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
  const { wanted, found } = useSyncExternalStore(recordHere.subscribe, recordHere.state)
  const shown = useSyncExternalStore(media.subscribe, media.shown)
  const signedIn = isSignedIn(account)
  useEffect(() => {
    if (wanted && signedIn) recordHere.locate(onOpen)
  }, [wanted, signedIn, onOpen])
  // The button stays for another tap until a take records: a microphone asked for the first time may
  // answer only after the browser's and the phone's own questions.
  const recording = shown.recording?.phase === 'recording'
  useEffect(() => {
    if (recording) recordHere.close()
  }, [recording])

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
  const problem = found && 'problem' in found ? found.problem : null
  // A problem is told until the visitor opens a place of their own.
  if (problem && shown.place) return null
  // Closable while it looks too: a flight to the place that the visitor's drag ended opens no place.
  if (!found || 'problem' in found || !shown.place || !samePlace(shown.place, found.at)) {
    return (
      <div data-testid="record-here" className={`${CARD} items-start`}>
        {problem ? <p role="alert" className="flex-1 text-foreground">{problem}</p> : <p role="status" className="flex-1">Finding where you stand…</p>}
        <button aria-label="Close" className={ICON_BUTTON} onClick={recordHere.close}><X className="size-4" /></button>
      </div>
    )
  }
  // The take's own row shows it starting.
  if (shown.recording) return null
  return (
    <div data-testid="record-here" className={`${CARD} flex-col`}>
      {found.accuracyM > SAME_PLACE_M && <p>Your position is known to within {Math.round(found.accuracyM)} m.</p>}
      <HowToRecord length={`It records ${RECORD_HERE_S} seconds`} />
      {/* A browser starts a microphone only in a tap: this is the one. */}
      <button
        className={LARGE_PRIMARY_BUTTON}
        onClick={() => media.record(RECORD_HERE_S)}
      >
        Record here
      </button>
    </div>
  )
}

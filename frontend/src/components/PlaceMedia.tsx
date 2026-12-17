// A visitor's recordings and photos of the open place (lib/media-keeper.ts), at its row under the search
// field. On a touch screen, where a visitor stands at the place, the row carries a microphone, and signed
// in a camera (MediaButtons; a desktop has neither); for a visitor who came to record, the microphone is
// the card's wide button with its word. A tap on the microphone records at once, until Stop;
// one thing at a time, as a phone's camera takes the microphone from a take. Under the row (PlaceMedia):
// the take while it runs, with its level and how to help it in icons and a few words; where the browser
// kept the microphone, the way to the phone's own; each recording or photo as one chip, which looks the
// same from the tap until the map has it, however its sending goes (on a weak signal it went, waited and
// went again, and the chips of a photo and a take changed places and words: the owner, 2026-12-16), and
// says only when the map refused it; signed out an invitation to sign in to keep one's takes. A chip
// opens by a tap to play or look at, from the page until the account keeps it.
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { Camera, CircleStop, CloudUpload, Ear, Image as ImageIcon, MessageCircle, Mic, Play, Trash2, UserRound, Wind, X } from 'lucide-react'
import { mediaUrl } from '../lib/media'
import type { MediaKeeper, Pending } from '../lib/media-keeper'
import { samePlace } from '../lib/place-rules'
import { MICROPHONE_ID, cameToRecord } from '../lib/record-here'
import { LEVELS_SHOWN } from '../lib/recorder'
import { searchFlight } from '../lib/search-flight'
import { OpenInRealBrowser } from './RecordHere'
import { ICON_BUTTON, LARGE_PRIMARY_BUTTON, PRIMARY_BUTTON, TEXT_LINK } from './ui/button'

const CHIP = 'flex h-8 items-center gap-1.5 rounded-md border border-border px-2.5 text-sm hover:bg-accent'

/** The live level's bars span these dBFS: a phone's microphone hisses near the bottom, a loud street
 *  fills them. */
const LEVEL_SHOWN_DBFS = { from: -90, to: -20 }

/** m:ss */
const clock = (seconds: number) => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, '0')}`
const when = (ms: number) => new Date(ms).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })
/** An upload on its way, waiting to be sent again by itself, or refused, waiting for the visitor. */
const stateOf = (upload: Pending) => upload.sending ? 'saving' : upload.resendAt === null ? 'refused' : 'waiting'

/** The microphone, and signed in the camera, in the open place's row, on a touch screen only. */
/** The microphone. A browser starts one only in a tap: this is the one, and the take starts at once.
 *  `worded`, for the visitor who came to record, it is the card's wide button with its word. */
function Microphone({ media, worded = false }: { media: MediaKeeper, worded?: boolean }) {
  const shown = useSyncExternalStore(media.subscribe, media.shown)
  // While the map flies to a place the visitor chose, the place open is being left: no take begins at it.
  const leaving = useSyncExternalStore(searchFlight.subscribe, searchFlight.flying)
  return (
    <button id={MICROPHONE_ID} aria-label="Record the sound here" className={worded ? LARGE_PRIMARY_BUTTON : ICON_BUTTON} disabled={shown.recording != null || leaving} onClick={() => media.record()}>
      <Mic className="size-5" />{worded && 'Record'}
    </button>
  )
}

export function MediaButtons({ media }: { media: MediaKeeper }) {
  const shown = useSyncExternalStore(media.subscribe, media.shown)
  const camera = useRef<HTMLInputElement>(null)
  if (!shown.place) return null
  return (
    <div className="hidden pointer-coarse:flex">
      {!cameToRecord && <Microphone media={media} />}
      {shown.account && (
        <>
          <button aria-label="Add a photo of this place" className={ICON_BUTTON} disabled={shown.recording != null} onClick={() => camera.current?.click()}>
            <Camera className="size-5" />
          </button>
          <input
            ref={camera}
            data-testid="photo-input"
            type="file"
            accept="image/*"
            hidden
            onChange={event => {
              const file = event.target.files?.[0]
              event.target.value = ''
              if (file) void media.addPhoto(file)
            }}
          />
        </>
      )}
    </div>
  )
}

/** A phone held by its sides: a fingertip on each long side, a microphone at each end, in lucide's stroke. */
function HeldBySides() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={2} strokeLinecap="round" strokeLinejoin="round" className="size-4 shrink-0" aria-hidden="true">
      <rect x="8" y="2" width="8" height="20" rx="2" />
      <path d="M12 6h.01M12 18h.01" />
      <path fill="currentColor" d="M8 9a3 3 0 0 0 0 6zM16 9a3 3 0 0 1 0 6z" />
    </svg>
  )
}

/** How to help a take, said from the microphone's tap as icons with a few words, verb first (a scanner
 *  reads two words): the noise, not the wind, which turns the row red while it blows; the phone held by
 *  its sides; and that what the visitor says is read, and answered by e-mail when an account made it. */
function WhileRecording({ windy, signedIn }: { windy: boolean, signedIn: boolean }) {
  const ROW = 'flex items-center gap-2'
  return (
    <ul role="list" className="flex flex-col gap-1 text-foreground">
      <li className={`${ROW} ${windy ? 'font-medium text-destructive' : ''}`}>
        {windy ? <Wind className="size-4 shrink-0" aria-hidden="true" /> : <Ear className="size-4 shrink-0" aria-hidden="true" />}
        {/* A status from the take's start, so that a screen reader hears the wind come. */}
        <span data-testid="wind" role="status" aria-atomic="true">{windy ? 'Wind: turn your back to it' : 'Record the noise, not the wind'}</span>
      </li>
      <li className={ROW}><HeldBySides />Hold it by the sides</li>
      <li className={ROW}><MessageCircle className="size-4 shrink-0" aria-hidden="true" />{signedIn ? 'Say anything to us: we answer by e-mail' : 'Say anything about this place or the map'}</li>
    </ul>
  )
}

/** The last tenths' levels as bars, newest at the right, as a phone's voice recorder draws them: one bar
 *  filling would read as the time passing. Its value is the loudest of them. */
function SoundLevels({ levels }: { levels: number[] }) {
  const { from, to } = LEVEL_SHOWN_DBFS
  const shown = (level: number | undefined) => Math.max(from, Math.min(to, level ?? from))
  return (
    <span role="meter" aria-label="Sound level" aria-valuemin={from} aria-valuemax={to} aria-valuenow={Math.round(shown(Math.max(...levels)))} className="flex h-5 items-center gap-0.5">
      {Array.from({ length: LEVELS_SHOWN }, (_, k) => (
        <span key={k} className="min-h-0.5 w-0.5 rounded-full bg-foreground" style={{ height: `${(shown(levels[levels.length - LEVELS_SHOWN + k]) - from) / (to - from) * 100}%` }} />
      ))}
    </span>
  )
}

/** What is open, by its id (an upload kept stays open as its item), with the address it plays or shows
 *  from, made in the tap that opened it: the page's own copy for an upload. */
type Opened = { id: string, kind: 'sound' | 'photo', src: string }

export default function PlaceMedia({ media, onSignIn }: { media: MediaKeeper, onSignIn: () => void }) {
  const shown = useSyncExternalStore(media.subscribe, media.shown)
  const [opened, setOpened] = useState<Opened | null>(null)
  const player = useRef<HTMLAudioElement>(null)
  useEffect(() => () => {
    if (opened?.src.startsWith('blob:')) URL.revokeObjectURL(opened.src)
  }, [opened])
  const { place, recording } = shown
  if (!place) return null
  // The account's, and those this browser takes without one, which the account claims.
  const pending = shown.pending.filter(upload => (upload.account === shown.account || upload.account === null) && samePlace(upload, place))
  const items = shown.items ?? []
  const sentWithoutAccount = shown.sentWithoutAccount && !shown.account
  const unclaimed = shown.account ? shown.unclaimed : 0
  const claimFailed = Boolean(shown.account) && shown.claimFailed
  if (!cameToRecord && !recording && !shown.problem && pending.length === 0 && items.length === 0 && !sentWithoutAccount && !unclaimed && !claimFailed) return null
  const upload = pending.find(each => each.id === opened?.id)
  const item = upload ? undefined : items.find(each => each.id === opened?.id)
  const close = () => {
    player.current?.pause()
    setOpened(null)
  }
  /** Opens an upload or an item, or closes it; a recording starts playing in the tap, the one moment
   *  iOS lets a page play sound. */
  const toggle = (each: { id: string, kind: 'sound' | 'photo' }, source: string | Blob) => {
    if (opened?.id === each.id) return close()
    const src = typeof source === 'string' ? source : URL.createObjectURL(source)
    setOpened({ id: each.id, kind: each.kind, src })
    const audio = player.current
    if (!audio) return
    audio.pause()
    if (each.kind !== 'sound') return
    audio.src = src
    void audio.play().catch(() => {})
  }
  const shownKind = (upload ?? item) && opened?.kind
  const problem = shown.problem && <p role="alert" className="text-destructive">{shown.problem}</p>
  return (
    <div data-testid="place-media" className="flex flex-col gap-2 border-t border-border px-3 py-2 text-sm text-muted-foreground">
      {cameToRecord && !recording && <Microphone media={media} worded />}
      {recording && (
        <div className="flex items-center gap-3">
          {recording.phase === 'held' ? (
            <button className={`${TEXT_LINK} flex-1 text-left font-medium text-foreground`} onClick={media.resumeRecording}>Tap to start recording</button>
          ) : (
            // From the tap the take's own row, its mark grey until the microphone comes: the browser's
            // question is what the visitor reads meanwhile.
            <span data-testid={recording.phase === 'recording' ? 'recording-time' : 'recording-waits'} role={recording.phase === 'recording' ? undefined : 'status'} aria-label={recording.phase === 'recording' ? undefined : 'Waiting for the microphone'} className="flex flex-1 items-center gap-2 font-medium text-foreground tabular-nums">
              <span className="flex size-4 shrink-0 items-center justify-center" aria-hidden="true"><span className={`size-2.5 rounded-full ${recording.phase === 'recording' ? 'animate-pulse bg-red-600' : 'bg-muted-foreground'}`} /></span>
              {clock(recording.seconds)}
              {recording.phase === 'recording' && <SoundLevels levels={recording.levels} />}
            </span>
          )}
          {/* A tap records at once, so a tap not meant is undone here, before the take is kept. */}
          {recording.phase === 'recording' && (
            <button aria-label="Discard this recording" className={ICON_BUTTON} onClick={media.discardRecording}><Trash2 className="size-4" /></button>
          )}
          <button className={PRIMARY_BUTTON} onClick={media.stopRecording}>
            <CircleStop className="size-4" /> {recording.phase === 'recording' ? 'Stop' : 'Cancel'}
          </button>
        </div>
      )}
      {recording && <WhileRecording windy={recording.windy} signedIn={Boolean(shown.account)} />}
      {/* Where the browser kept the microphone and the phone has its own to offer, the way there says it all. */}
      {shown.microphoneKept ? <OpenInRealBrowser gives="to record" focused className={`${CHIP} self-start font-medium text-foreground`}>{problem}</OpenInRealBrowser> : problem}
      {(pending.length > 0 || items.length > 0) && (
        <div className="flex flex-wrap gap-1.5">
          {pending.map(each => (
            <button key={each.id} aria-label={{ saving: 'Saving', waiting: 'Waiting', refused: 'Not kept' }[stateOf(each)]} aria-pressed={opened?.id === each.id} className={`${CHIP} ${stateOf(each) === 'refused' ? 'text-destructive' : ''}`} onClick={() => toggle(each, each.body)}>
              {stateOf(each) === 'refused' ? 'Not kept' : <><CloudUpload className="size-4" /> {each.kind === 'sound' ? clock(each.durationS ?? 0) : 'Photo'}</>}
            </button>
          ))}
          {items.map(each => (
            <button key={each.id} data-testid="media-item" aria-pressed={opened?.id === each.id} title={when(each.takenAt)} className={`${CHIP} text-foreground`} onClick={() => toggle(each, mediaUrl(each.id))}>
              {each.kind === 'sound'
                ? <><Play className="size-4" /> {clock(each.durationS ?? 0)}</>
                : <><ImageIcon className="size-4" /> Photo</>}
            </button>
          ))}
        </div>
      )}
      {claimFailed && (
        <p role="alert" className="text-destructive">
          The recordings this phone sent without an account could not be added to your account yet. The map tries again.
        </p>
      )}
      {unclaimed > 0 && (
        <p role="alert" className="text-destructive">
          {unclaimed === 1 ? 'A recording' : `${unclaimed} recordings`} this phone sent without an account could not be added: your account is full.
        </p>
      )}
      {sentWithoutAccount && (
        <div role="status">
          <button className="flex min-h-11 w-full items-center gap-2 text-left text-foreground" onClick={onSignIn}>
            <UserRound className="size-4 shrink-0" aria-hidden="true" />
            <span>Keep your recordings and places: <span className={TEXT_LINK}>sign in</span></span>
          </button>
        </div>
      )}
      {/* Always there, so that a tap can start it. */}
      <audio ref={player} controls preload="none" hidden={shownKind !== 'sound'} className="h-9 w-full" />
      {shownKind === 'photo' && <img src={opened?.src} alt="Photo of this place" className="max-h-[max(8rem,calc(50dvh-14rem))] w-full rounded object-contain" />}
      {/* Until it is kept it plays from the page; it can be sent at once, a save that never ends too, or given up. */}
      {upload && (
        <p className="flex flex-wrap items-center gap-x-3">
          {{
            saving: <span className="flex-1">Saving…</span>,
            waiting: <span className="flex-1">Waiting to be sent{upload.problem ? `: ${upload.problem}` : '.'}</span>,
            refused: <span className="flex-1 text-destructive">Not kept: {upload.problem}</span>,
          }[stateOf(upload)]}
          <button className={TEXT_LINK} onClick={() => media.retry(upload.id)}>Send again</button>
          <button
            className={TEXT_LINK}
            onClick={() => {
              close()
              media.discard(upload.id)
            }}
          >
            Discard
          </button>
          <button aria-label="Close" className={ICON_BUTTON} onClick={close}><X className="size-4" /></button>
        </p>
      )}
      {item && (
        <p className="flex items-center gap-3">
          <span className="flex-1">{when(item.takenAt)}</span>
          <button
            className={TEXT_LINK}
            onClick={() => {
              if (!window.confirm(item.kind === 'sound' ? 'Delete this recording?' : 'Delete this photo?')) return
              close()
              void media.remove(item.id)
            }}
          >
            Delete
          </button>
          <button aria-label="Close" className={ICON_BUTTON} onClick={close}><X className="size-4" /></button>
        </p>
      )}
    </div>
  )
}

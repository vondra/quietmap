// A visitor's recordings and photos of the open place (lib/media-keeper.ts), at its row under the search
// field. On a touch screen, where a visitor stands at the place, the row carries a microphone, and signed
// in a camera (MediaButtons; a desktop has neither). The microphone first says what a take hears and how
// to help it, and its OK starts the take, which runs until Stop. Under the row (PlaceMedia): that, the take
// while it runs with its level and a word while wind blows on it, what is on its way, waits to be sent or
// was refused, a word once a take went without an account, and the place's items, each opened by a tap to
// play or look at, from the page until the account keeps it.
import { useEffect, useRef, useState, useSyncExternalStore } from 'react'
import { Camera, CircleStop, Clock, Image as ImageIcon, LoaderCircle, Mic, Play, X } from 'lucide-react'
import { mediaUrl, toldWithoutAccount, withoutAccountNoteDue } from '../lib/media'
import type { MediaKeeper, Pending } from '../lib/media-keeper'
import { samePlace } from '../lib/place-rules'
import { LEVELS_SHOWN } from '../lib/recorder'
import { BUTTON, ICON_BUTTON, PRIMARY_BUTTON, TEXT_LINK } from './ui/button'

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
export function MediaButtons({ media }: { media: MediaKeeper }) {
  const shown = useSyncExternalStore(media.subscribe, media.shown)
  const camera = useRef<HTMLInputElement>(null)
  if (!shown.place) return null
  return (
    <div className="hidden pointer-coarse:flex">
      <button aria-label="Record the sound here" className={ICON_BUTTON} disabled={shown.recording != null} onClick={() => media.ask(true)}>
        <Mic className="size-5" />
      </button>
      {shown.account && (
        <>
          <button aria-label="Add a photo of this place" className={ICON_BUTTON} onClick={() => camera.current?.click()}>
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

/** What a take hears and how to help it, said before a take; not signed in (or not known yet), once,
 *  that a take without an account comes to us with its place, and where this browser can claim it, that
 *  signing in shows it: told once shown to a session known to be signed out, and gone once it is known
 *  to be signed in. */
export function HowToRecord({ account }: { account: string | null | undefined }) {
  const [due] = useState(withoutAccountNoteDue)
  const told = typeof account === 'string' ? null : due
  useEffect(() => {
    if (told && account === null) toldWithoutAccount()
  }, [told, account])
  return (
    <>
      <p className="text-foreground">
        It hears the noise around you, and wind spoils it: hold the phone by its sides, its microphones free.
        Say anything about this place or the map, we read it, then let it be quiet for a while. It records until Stop.
      </p>
      {told && (
        <p data-testid="without-account-note">
          {told === 'claimable' ? 'Sent to us with its place. Sign in to see it later.' : 'Sent to us with its place.'}
        </p>
      )}
    </>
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
  if (!shown.asking && !recording && !shown.problem && pending.length === 0 && items.length === 0 && !sentWithoutAccount && !unclaimed && !claimFailed) return null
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
  return (
    <div data-testid="place-media" className="flex flex-col gap-2 border-t border-border px-3 py-2 text-sm text-muted-foreground">
      {shown.asking && (
        <div className="flex flex-col gap-2">
          <HowToRecord account={shown.account} />
          <div className="flex justify-end gap-2">
            <button className={BUTTON} onClick={() => media.ask(false)}>Cancel</button>
            <button className={PRIMARY_BUTTON} onClick={() => media.record()}>OK, record</button>
          </div>
        </div>
      )}
      {recording && (
        <div className="flex items-center gap-3">
          {recording.phase === 'asking' && <span className="flex-1">Waiting for the microphone…</span>}
          {recording.phase === 'held' && (
            <button className={`${TEXT_LINK} flex-1 text-left font-medium text-foreground`} onClick={media.resumeRecording}>Tap to start recording</button>
          )}
          {recording.phase === 'recording' && (
            <span data-testid="recording-time" className="flex flex-1 items-center gap-2 font-medium text-foreground tabular-nums">
              <span className="size-2.5 animate-pulse rounded-full bg-red-600" aria-hidden="true" />
              {recording.secondsMax === null ? clock(recording.seconds) : `${clock(recording.secondsMax - recording.seconds)} left`}
              <SoundLevels levels={recording.levels} />
            </span>
          )}
          <button className={PRIMARY_BUTTON} onClick={media.stopRecording}>
            <CircleStop className="size-4" /> {recording.phase === 'recording' ? 'Stop' : 'Cancel'}
          </button>
        </div>
      )}
      {recording?.windy && <p role="status" className="text-destructive">Wind on the microphone: shelter it, behind a wall or with your back to the wind.</p>}
      {shown.problem && <p role="alert" className="text-destructive">{shown.problem}</p>}
      {(pending.length > 0 || items.length > 0) && (
        <div className="flex flex-wrap gap-1.5">
          {pending.map(each => (
            <button key={each.id} aria-pressed={opened?.id === each.id} className={`${CHIP} ${stateOf(each) === 'refused' ? 'text-destructive' : ''}`} onClick={() => toggle(each, each.body)}>
              {{
                saving: <><LoaderCircle className="size-4 animate-spin" /> Saving</>,
                waiting: <><Clock className="size-4" /> Waiting</>,
                refused: 'Not kept',
              }[stateOf(each)]}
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
        <p role="alert" className="text-xs text-destructive">
          The recordings this phone sent without an account could not be added to your account yet. The map tries again.
        </p>
      )}
      {unclaimed > 0 && (
        <p role="alert" className="text-xs text-destructive">
          {unclaimed === 1 ? 'A recording' : `${unclaimed} recordings`} this phone sent without an account could not be added: your account is full.
        </p>
      )}
      {sentWithoutAccount && (
        <p role="status" className="text-xs">
          Sent without an account. <button className={TEXT_LINK} onClick={onSignIn}>Sign in</button> on this phone to keep your recordings in your account.
        </p>
      )}
      {/* Always there, so that a tap can start it. */}
      <audio ref={player} controls preload="none" hidden={shownKind !== 'sound'} className="h-9 w-full" />
      {shownKind === 'photo' && <img src={opened?.src} alt="Photo of this place" className="max-h-[max(8rem,calc(50dvh-14rem))] w-full rounded object-contain" />}
      {/* Until it is kept it plays from the page; it can be sent at once, a save that never ends too, or given up. */}
      {upload && (
        <p className="flex flex-wrap items-center gap-x-3 text-xs">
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
        <p className="flex items-center gap-3 text-xs">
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

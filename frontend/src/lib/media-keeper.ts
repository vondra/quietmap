// A visitor's recordings and photos at the open place: one keeper for the page, above the desktop card
// and the phone sheet that both draw it (components/PlaceMedia.tsx). It holds the place's items, what is
// on its way to the account, and the recording, which belongs to the account and the place it started
// at, or to where the phone stood once it walked on from the place its position had opened
// (take-place.ts): another place or account ends it, kept for its own. A take or a photo stays in the browser until
// its account keeps it, through a sign-out, a reload and back (pending-uploads.ts), and goes one at a
// time, the smallest first, in parts, so that what a weak line already carried is not sent again (upload-in-parts.ts), sent
// again by itself after a pause that grows while nothing gets through, at once when the browser is back
// online or the page back on the screen, under its id, so one copy is kept; meanwhile the visitor can
// send it again at once or discard it. Nothing goes before the session is known, and a take made before it was goes the way
// the session then says. A take made signed out goes without an account (given with its pressing of
// record) under the browser's id, kept with it, by that route whoever signs in later, and the account
// signed in claims what this browser sent, again when one lands after the sign-in, again after a claim
// that failed, saying a claim that failed or that its room could not take. A limit's reopening the
// server gives is kept with the take, through a reload. A microphone the browser refused is offered again
// once the browser allows it, without a reload (refusal-lifted.ts).
import { claimAnonymousTakes, deleteMedia, deviceId, listMedia, newMediaId, tookWithoutAccount, uploadMedia, type MediaItem, type Upload } from './media.ts'
import { forgetPendingUpload, storePendingUpload, storedPendingUploads } from './pending-uploads.ts'
import { photoOf } from './photo.ts'
import { samePlace } from './place-rules.ts'
import { recordHere } from './record-here.ts'
import { whenRefusalLifted } from './refusal-lifted.ts'
import { placeOfATake, whereStood } from './take-place.ts'
import type { Recorder, RecordingPhase, startRecording } from './recorder.ts'

type Point = { lat: number, lng: number }

/** The pauses before an upload not kept is sent again by itself, after its 1st, 2nd, 3rd and each later
 *  failure: a weak signal comes back within seconds or minutes, and a phone's data is spared. */
const RESEND_PAUSES_MS = [5_000, 15_000, 60_000, 300_000]

export interface Pending extends Upload {
  /** Its sending on its way, which another sending of it or a discard aborts. */
  sending: AbortController | null
  /** Why the last sending did not keep it; null before one ended. */
  problem: string | null
  /** When it is sent again by itself (the page's clock, ms); null once the server refused it, until the
   *  visitor sends it again. */
  resendAt: number | null
  /** Sendings in a row after which the server held no more of it, which lengthen the pause before the next. */
  failures: number
  /** The bytes of it the server last said it holds. */
  stands: number
}

interface MediaShown {
  /** The account and the open place the items are for: null signed out, undefined while the session
   *  is not known yet. */
  account: string | null | undefined
  place: Point | null
  /** The place's items, the latest first; null until they come. */
  items: MediaItem[] | null
  /** Recordings and photos not yet kept, of every place and account. */
  pending: Pending[]
  /** The take while it runs: its phase, seconds taken, the last blocks' levels (dBFS, recorder.ts),
   *  and whether wind blows on the microphone. */
  recording: { phase: RecordingPhase, seconds: number, levels: number[], windy: boolean } | null
  /** What went wrong with the last recording or photo before it could be sent. */
  problem: string | null
  /** The browser kept the microphone from the last tap: the phone's own browser may give it. */
  microphoneKept: boolean
  /** A take of this page went without an account. */
  sentWithoutAccount: boolean
  /** Takes this browser sent without an account that the account signed in had no room to claim. */
  unclaimed: number
  /** The last claim did not reach the map: it is asked again. */
  claimFailed: boolean
}

const samePoint = (a: Point | null, b: Point | null) => a?.lat === b?.lat && a?.lng === b?.lng
/** What the browser keeps of an upload on its way. */
const uploadOf = ({ id, account, device, notBefore, kind, lat, lng, takenAt, durationS, body, details }: Pending): Upload =>
  ({ id, account, device, notBefore, kind, lat, lng, takenAt, durationS, body, details })
/** A claim that did not reach the map is asked again after this. */
const CLAIM_AGAIN_MS = 30_000

/** The keeper, recording with `start` (recorder.ts's `startRecording`). */
export function createMediaKeeper(start: typeof startRecording) {
  let shown: MediaShown = { account: undefined, place: null, items: null, pending: [], recording: null, problem: null, microphoneKept: false, sentWithoutAccount: false, unclaimed: 0, claimFailed: false }
  const listeners = new Set<() => void>()
  /** Ends the watch for the browser to allow the microphone it refused, kept only while that refusal is said. */
  let stopWatchingTheRefusal = () => {}
  const show = (next: Partial<MediaShown>) => {
    // The way to a browser that gives the microphone belongs to the microphone's problem alone.
    if ('problem' in next) {
      stopWatchingTheRefusal()
      next = { microphoneKept: false, ...next }
    }
    shown = { ...shown, ...next }
    listeners.forEach(listener => listener())
  }
  let recorder: Recorder | null = null
  /** A take is ending because the page moved on to another place or account: the map stays with that. */
  let movingOn = false
  const change = (id: string, fields: Partial<Pending>) =>
    show({ pending: shown.pending.map(pending => pending.id === id ? { ...pending, ...fields } : pending) })
  /** An upload waiting for its turn, which comes at once. */
  const waiting = (upload: Upload): Pending => ({ ...upload, sending: null, problem: null, resendAt: Math.max(Date.now(), upload.notBefore ?? 0), failures: 0, stands: 0 })

  async function send(id: string) {
    const upload = shown.pending.find(pending => pending.id === id)
    // Every sending passes here, Send again too: none before the session is known, nor before the time
    // the server gave.
    if (!upload || !sendsNow(upload) || (upload.notBefore ?? 0) > Date.now()) return
    upload.sending?.abort()
    const sending = new AbortController()
    change(id, { sending })
    const answer = await uploadMedia(upload, sending.signal)
    const now = shown.pending.find(pending => pending.id === id)
    // Sent again or discarded meanwhile.
    if (now?.sending !== sending) return
    if ('problem' in answer) {
      const failures = answer.stands > now.stands ? 1 : now.failures + 1
      const pause = RESEND_PAUSES_MS[Math.min(failures, RESEND_PAUSES_MS.length) - 1]
      change(id, { sending: null, problem: answer.problem, failures, stands: Math.max(answer.stands, now.stands), resendAt: answer.refused ? null : answer.retryAt ?? Date.now() + pause, notBefore: answer.retryAt })
      if (answer.retryAt) void storePendingUpload(uploadOf({ ...now, notBefore: answer.retryAt }))
    } else {
      void forgetPendingUpload(id)
      // A take without an account is listed to nobody until claimed.
      const here = upload.account && shown.account === upload.account && shown.place && samePlace(answer, shown.place)
      show({
        pending: shown.pending.filter(pending => pending.id !== id),
        items: here ? [answer, ...(shown.items ?? []).filter(item => item.id !== answer.id)] : shown.items,
        sentWithoutAccount: shown.sentWithoutAccount || upload.account === null,
      })
      // Landed after a sign-in, it is the account's too.
      if (upload.account === null && shown.account) claimSentWithoutAccount(shown.account)
    }
    resendNextDue()
  }

  let resendTimer: ReturnType<typeof setTimeout> | undefined
  /** Sends the open account's smallest upload whose time has come, when none is on its way, or waits for
   *  the one whose time comes first. The smallest, so that on a weak line one arrives soon: a take of
   *  0.6 MB waited 89 s behind a 7 MB photo made before it (a phone's trial, 2026-12-16). Another
   *  account's would be refused: they wait for their account. */
  function resendNextDue() {
    clearTimeout(resendTimer)
    if (shown.pending.some(pending => pending.sending)) return
    const now = Date.now()
    const sooner = (a: Pending, b: Pending) => a.resendAt! <= now && b.resendAt! <= now ? a.body.size <= b.body.size : a.resendAt! <= b.resendAt!
    const next = shown.pending.filter(pending => sendsNow(pending) && pending.resendAt !== null)
      .reduce<Pending | null>((first, pending) => first && sooner(first, pending) ? first : pending, null)
    if (!next) return
    const wait = next.resendAt! - now
    if (wait > 0) resendTimer = setTimeout(resendNextDue, wait)
    else void send(next.id)
  }

  /** The open account's uploads waiting for their time are sent now, one after another. */
  function resendWaitingNow() {
    const now = Date.now()
    show({ pending: shown.pending.map(pending => sendsNow(pending) && pending.resendAt !== null
      ? { ...pending, resendAt: Math.max(now, pending.notBefore ?? 0) } : pending) })
    resendNextDue()
  }

  /** An upload this page sends now, the session known: the account's shown, or one without an account, by
   *  its own route. */
  const sendsNow = (pending: Pending) => shown.account !== undefined && pending.account !== undefined && (pending.account === null || pending.account === shown.account)

  /** The session known, the takes made before it go its way: the account's, or none. */
  function decideUndecided() {
    const account = shown.account
    if (account === undefined || !shown.pending.some(pending => pending.account === undefined)) return
    show({ pending: shown.pending.map(pending => {
      if (pending.account !== undefined) return pending
      // Where the phone stood is an account's take's to say: a take that turns out to have none drops it.
      const decided = { ...pending, account, ...(account === null ? { details: Object.fromEntries(Object.entries(pending.details).filter(([said]) => said !== 'stood')) } : {}) }
      void storePendingUpload(uploadOf(decided))
      return decided
    }) })
  }

  let claimTimer: ReturnType<typeof setTimeout> | undefined
  /** The account claims the takes this browser sent without an account, listed then at the open place; a
   *  claim that fails is said and asked again. */
  function claimSentWithoutAccount(account: string) {
    clearTimeout(claimTimer)
    void claimAnonymousTakes(account).then(answer => {
      if (shown.account !== account) return
      if (!answer) {
        show({ claimFailed: true })
        claimTimer = setTimeout(() => claimSentWithoutAccount(account), CLAIM_AGAIN_MS)
        return
      }
      show({ claimFailed: false, unclaimed: answer.left, ...(answer.claimed ? { items: null } : {}) })
      if (answer.claimed) listItems(account, shown.place)
    })
  }
  window.addEventListener('online', resendWaitingNow)
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') resendWaitingNow()
  })

  /** Holds what was made at the open place for its account, or for none, in the browser too, and sends
   *  it in its turn. */
  function queueUpload(at: { account: string | null | undefined, place: Point }, fields: Pick<Upload, 'kind' | 'takenAt' | 'body' | 'durationS' | 'details'>) {
    const withoutAccount = typeof at.account !== 'string'
    const upload: Upload = { id: newMediaId(), account: at.account, ...(withoutAccount ? { device: deviceId() } : {}), ...at.place, ...fields }
    void storePendingUpload(upload)
    if (withoutAccount) tookWithoutAccount()
    show({ pending: [...shown.pending, waiting(upload)] })
    resendNextDue()
  }

  /** Fetches the account's items at `place` for the page, if it still shows them. */
  function listItems(account: string, place: Point | null) {
    if (!place) return
    void listMedia(place).then(items => {
      if (!items || shown.account !== account || !samePoint(shown.place, place)) return
      // A list asked before an upload was kept may lack it.
      const merged = new Map([...items, ...(shown.items ?? [])].map(item => [item.id, item]))
      show({ items: [...merged.values()].sort((a, b) => b.takenAt - a.takenAt) })
    })
  }

  void storedPendingUploads().then(stored => {
    const known = new Set(shown.pending.map(pending => pending.id))
    const restored = stored.filter(upload => !known.has(upload.id)).sort((a, b) => a.takenAt - b.takenAt).map(waiting)
    show({ pending: [...restored, ...shown.pending] })
    decideUndecided()
    resendNextDue()
  })

  return {
    subscribe(listener: () => void) {
      listeners.add(listener)
      return () => void listeners.delete(listener)
    },
    shown: () => shown,

    /** The page shows `place` for `account` (null: none, or signed out; undefined: not known yet): its
     *  items are fetched, again at each call until they come (the page calls when it comes back to the
     *  screen). An account appearing does not end a take: it becomes the account's. */
    open(account: string | null | undefined, place: Point | null) {
      const accountChanged = account !== shown.account
      // Another place, or another account than one known, ends what was begun; the session learned or an
      // account appearing does not.
      const ended = !samePoint(place, shown.place) || (accountChanged && Boolean(shown.account))
      if (ended) {
        movingOn = true
        recorder?.stop()
        movingOn = false
      }
      // The same point chosen anew is another selection: the keeper holds the one open, which says who opened it.
      if (!accountChanged && !ended && place !== shown.place) show({ place })
      if (accountChanged || ended) {
        show({ account, place, items: null, ...(ended ? { problem: null } : {}), ...(accountChanged ? { unclaimed: 0, claimFailed: false } : {}) })
      }
      if (accountChanged) {
        clearTimeout(claimTimer)
        decideUndecided()
        if (account) claimSentWithoutAccount(account)
        resendWaitingNow()
      }
      if (!account || !place || shown.items) return
      listItems(account, place)
    },

    /** Records at the open place until stopped; called in a tap. */
    record() {
      if (recorder || !shown.place) return
      // The take is the place's and its opener's as it starts: ended by opening another, it is filed by these.
      const at = { account: shown.account, place: shown.place, byPhone: recordHere.openedByPhone(shown.place) }
      show({ problem: null })
      const fixesTaken = recordHere.fixesOfATake()
      recorder = start((phase, seconds, levels, windy) => show({ recording: { phase, seconds, levels, windy } }), (take, problem, microphoneKept, microphoneRefused) => {
        recorder = null
        const fixes = fixesTaken()
        show({ recording: null, problem: problem ?? null, microphoneKept: Boolean(microphoneKept) })
        // Allowed since, the place offers its microphone again; a take begins only at the visitor's tap.
        if (microphoneRefused) stopWatchingTheRefusal = whenRefusalLifted('microphone', () => show({ problem: null }))
        if (!take) return
        // An account that appeared while it recorded takes it. A take without one carries its place
        // alone, which is where the phone stood; that it stood there is said in an account's take only,
        // and kept meanwhile by a take whose session is not known yet.
        const account = at.account ?? shown.account
        const stood = whereStood(fixes, take.takenAt)
        const place = placeOfATake(at.place, at.byPhone, stood)
        queueUpload({ account, place }, { kind: 'sound', takenAt: take.takenAt, body: take.sound, durationS: take.durationS, details: stood && account !== null ? { ...take.details, stood: { ...stood, accuracyM: Math.round(stood.accuracyM) } } : take.details })
        if (place !== at.place && !movingOn) recordHere.followsATake(place)
      })
    },
    stopRecording: () => recorder?.stop(),
    discardRecording: () => recorder?.discard(),
    resumeRecording: () => recorder?.resume(),

    /** Keeps a photo the visitor took or chose at the open place. */
    async addPhoto(file: File) {
      if (!shown.account || !shown.place) return
      const at = { account: shown.account, place: shown.place }
      const photo = await photoOf(file)
      if (!photo) return show({ problem: 'This browser cannot read that photo. Try a JPEG.' })
      queueUpload(at, {
        kind: 'photo', takenAt: file.lastModified || Date.now(), body: photo.blob, durationS: null,
        details: { userAgent: navigator.userAgent, width: photo.width, height: photo.height, file: { type: file.type, bytes: file.size } },
      })
    },

    /** Sends it now, beside any other on its way. */
    retry: (id: string) => void send(id),
    discard(id: string) {
      shown.pending.find(pending => pending.id === id)?.sending?.abort()
      void forgetPendingUpload(id)
      show({ pending: shown.pending.filter(pending => pending.id !== id) })
      resendNextDue()
    },

    async remove(id: string) {
      const account = shown.account
      if (!account) return
      if (!(await deleteMedia(account, id))) return show({ problem: 'It could not be deleted. Try again.' })
      show({ items: shown.items && shown.items.filter(item => item.id !== id) })
    },
  }
}

export type MediaKeeper = ReturnType<typeof createMediaKeeper>

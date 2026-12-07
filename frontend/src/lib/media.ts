// A visitor's recordings and photos of places (server/src/routes/media.ts): listed within 30 m of a
// place, uploaded in parts (upload-in-parts.ts) under an id this page chose, so that a retry after a lost
// answer keeps one copy and goes on where the last stopped, read by the account's cookie and deleted.
// An upload and a deletion name the account the page shows, as every change of an account does
// (account.ts). A take recorded signed out goes without an account, with its point and time alone, under
// this browser's random device id, by which an account signed in here later claims it.
import { FLAC_HEADER_BYTES, FLAC_MIME, flacStream } from './flac.ts'
import { sendInParts } from './upload-in-parts.ts'

/** A recording or a photo an account keeps (the server's answer, and the row it keeps). */
export interface MediaItem {
  /** 32 hex digits, chosen by the page that uploaded it. */
  id: string
  kind: 'sound' | 'photo'
  lat: number
  lng: number
  /** When it was recorded or chosen, by the phone's clock (ms). */
  takenAt: number
  bytes: number
  /** A recording's length (s). */
  durationS: number | null
}

/** A recording or a photo on its way to the account it was made for. */
export interface Upload extends Omit<MediaItem, 'bytes'> {
  /** null: recorded signed out, sent without an account under `device`; undefined: recorded before the
   *  page knew whether the visitor was signed in, which decides as it learns. */
  account: string | null | undefined
  /** The browser's random id a take without an account goes under, kept with it. */
  device?: string
  /** Not sent again before this time (the page's clock, ms), as the server asked. */
  notBefore?: number
  /** A recording as the recorder's FLAC (flac.ts), or the WAV a page before it made; a photo as a JPEG. */
  body: Blob
  /** What the server keeps beside it, for levels computed later: the browser, the microphone, the
   *  processing the browser reports. */
  details: Record<string, unknown>
}

export const newMediaId = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, '0')).join('')

const DEVICE_KEY = 'quietmap.device'
/** This browser's random id, made once: under a lock where the browser has them, so that two tabs
 *  make one, else as the page starts; without storage, the page's own, which nothing can claim. */
let device: string | null = null
function deviceOrMade(): string {
  try {
    const kept = localStorage.getItem(DEVICE_KEY)
    if (kept) return kept
    const made = newMediaId()
    localStorage.setItem(DEVICE_KEY, made)
    return made
  } catch {
    return newMediaId()
  }
}
if (typeof navigator !== 'undefined' && navigator.locks) {
  void navigator.locks.request(DEVICE_KEY, () => { device = deviceOrMade() })
} else {
  device = deviceOrMade()
}
/** The browser's id a take without an account is kept and sent under. */
export const deviceId = () => device ??= deviceOrMade()

const TOOK_KEY = 'quietmap.took-without-account'
let took = false
/** This browser took without an account: an account signed in here then claims, and only then. */
export function tookWithoutAccount() {
  took = true
  try {
    localStorage.setItem(TOOK_KEY, '1')
  } catch {
    // The page remembers it for its own life.
  }
}
function hasTakenWithoutAccount(): boolean {
  try {
    return took || localStorage.getItem(TOOK_KEY) !== null
  } catch {
    return took
  }
}

export const mediaUrl = (id: string) => `/api/media/${id}`

/** The account's items within 30 m of `at`, the latest first; null when the map was not reached. */
export async function listMedia(at: { lat: number, lng: number }): Promise<MediaItem[] | null> {
  const response = await fetch(`/api/media?lat=${at.lat}&lng=${at.lng}`, { cache: 'no-store' }).catch(() => null)
  if (!response?.ok) return null
  return ((await response.json().catch(() => null)) as { items: MediaItem[] } | null)?.items ?? null
}

/** Why an upload was not kept, and whether the server refused it: then sending it unchanged again
 *  meets the same answer, while no answer, or a server that could not keep it then (5xx, 404, 408, too
 *  many uploads), may keep it later, from when a limit reopens if the server says (ms). */
export interface NotKept {
  problem: string
  refused: boolean
  retryAt?: number
  /** The bytes of it the server said it holds, in this sending: more than before, the line carries,
   *  however often it drops. */
  stands: number
}

/** Keeps `upload` with its account, or without one, until `signal` aborts it: the item kept, else why
 *  not. A take without an account carries nothing written: no details. A FLAC says its samples, by
 *  which the server holds room for the WAV it keeps. */
export async function uploadMedia(upload: Upload, signal: AbortSignal): Promise<MediaItem | NotKept> {
  const { account, body, details, id, lat, lng, takenAt } = upload
  // Read before any of it goes: a browser may no longer have the bytes of a Blob it kept.
  const head = await body.slice(0, FLAC_HEADER_BYTES).arrayBuffer().catch(() => null)
  if (!head) return { problem: 'This browser can no longer read it.', refused: true, stands: 0 }
  const stream = body.type === FLAC_MIME ? flacStream(new Uint8Array(head)) : null
  const { response, stands } = await sendInParts(account ? mediaUrl(id) : `/api/media/anonymous/${id}`, {
    'Content-Type': body.type,
    ...(account ? { 'X-Quietmap-Account': account } : { 'X-Quietmap-Device': upload.device ?? deviceId() }),
    'X-Quietmap-Media': encodeURIComponent(JSON.stringify(account ? { lat, lng, takenAt, details } : { lat, lng, takenAt })),
    ...(stream ? { 'X-Quietmap-Samples': String(stream.samples) } : {}),
  }, body, signal)
  if (response?.ok) {
    const item = await response.json().catch(() => null) as MediaItem | null
    if (item) return item
  }
  // No answer, or one cut short, leaves it unknown whether it was kept: sent again, it is kept once.
  if (!response || response.ok) return { problem: 'The map could not be reached.', refused: false, stands }
  // No such address is a server that takes no parts yet, or no more: the take goes once it does.
  const refused = response.status < 500 && ![404, 408, 429].includes(response.status)
  if (response.status === 401 || response.status === 409) return { problem: 'Signed out, or in as another account.', refused, stands }
  if (response.status === 413) return { problem: 'Too large to keep.', refused, stands }
  if (response.status === 404) return { problem: 'The map cannot take it now.', refused, stands }
  const answer = await response.json().catch(() => null) as { error?: string } | null
  const retryAfterS = Number(response.headers.get('Retry-After'))
  return { problem: answer?.error ?? 'The map could not keep it.', refused, stands, ...(retryAfterS > 0 ? { retryAt: Date.now() + retryAfterS * 1000 } : {}) }
}

/** The takes this browser sent without an account become `account`'s items, as many as its room takes:
 *  how many did and how many are left; none when it sent none, null when the map was not reached. */
export async function claimAnonymousTakes(account: string): Promise<{ claimed: number, left: number } | null> {
  if (!hasTakenWithoutAccount()) return { claimed: 0, left: 0 }
  const response = await fetch('/api/media/claim', { method: 'POST', headers: { 'X-Quietmap-Account': account, 'X-Quietmap-Device': deviceId() } }).catch(() => null)
  if (!response?.ok) return null
  return (await response.json().catch(() => null)) as { claimed: number, left: number } | null
}

/** Deletes the account's item `id`: whether it is gone. */
export async function deleteMedia(account: string, id: string): Promise<boolean> {
  const response = await fetch(mediaUrl(id), { method: 'DELETE', headers: { 'X-Quietmap-Account': account } }).catch(() => null)
  return response?.status === 204 || response?.status === 404
}

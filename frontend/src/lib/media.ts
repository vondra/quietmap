// A visitor's recordings and photos of places (server/src/routes/media.ts): listed within 30 m of a
// place, uploaded under an id this page chose, so that a retry after a lost answer keeps one copy, read
// by the account's cookie and deleted. An upload and a deletion name the account the page shows, as
// every change of an account does (account.ts). A take recorded signed out goes without an account,
// with its point and time alone, under this browser's random device id, by which an account signed in
// here later claims it.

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
  /** null: recorded signed out, sent without an account. */
  account: string | null
  body: Blob
  /** What the server keeps beside it, for levels computed later: the browser, the microphone, the
   *  processing the browser reports. */
  details: Record<string, unknown>
}

export const newMediaId = () => Array.from(crypto.getRandomValues(new Uint8Array(16)), byte => byte.toString(16).padStart(2, '0')).join('')

const DEVICE_KEY = 'quietmap.device'
const TOLD_KEY = 'quietmap.told-without-account'
/** This browser's random id, made with its first take sent without an account; null before one was. */
function deviceId(make: boolean): string | null {
  try {
    const kept = localStorage.getItem(DEVICE_KEY)
    if (kept || !make) return kept
    const made = newMediaId()
    localStorage.setItem(DEVICE_KEY, made)
    return made
  } catch {
    // Without storage the takes still go; no account can claim them, which the page says.
    return make ? newMediaId() : null
  }
}

/** What the page says once before a visitor's first take without an account: 'claimable' when this
 *  browser keeps what claims it, 'unclaimable' when it cannot (said every time), null once told. */
export function withoutAccountNoteDue(): 'claimable' | 'unclaimable' | null {
  try {
    localStorage.setItem(`${TOLD_KEY}.probe`, '1')
    localStorage.removeItem(`${TOLD_KEY}.probe`)
    return localStorage.getItem(TOLD_KEY) ? null : 'claimable'
  } catch {
    return 'unclaimable'
  }
}

export function toldWithoutAccount() {
  try {
    localStorage.setItem(TOLD_KEY, '1')
  } catch {
    // Without storage it is said again.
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
 *  meets the same answer, while no answer, or a server that could not keep it then (5xx, 408, too many
 *  uploads), may keep it later, from when a limit reopens if the server says (ms). */
export interface NotKept {
  problem: string
  refused: boolean
  retryAt?: number
}

/** Keeps `upload` with its account, or without one, until `signal` aborts it: the item kept, else why
 *  not. A take without an account carries nothing written: no details. */
export async function uploadMedia({ account, body, details, id, lat, lng, takenAt }: Upload, signal: AbortSignal): Promise<MediaItem | NotKept> {
  const response = await fetch(account ? mediaUrl(id) : `/api/media/anonymous/${id}`, {
    method: 'PUT',
    headers: {
      'Content-Type': body.type,
      ...(account ? { 'X-Quietmap-Account': account } : { 'X-Quietmap-Device': deviceId(true)! }),
      'X-Quietmap-Media': encodeURIComponent(JSON.stringify(account ? { lat, lng, takenAt, details } : { lat, lng, takenAt })),
    },
    body,
    signal,
  }).catch(() => null)
  if (response?.ok) {
    const item = await response.json().catch(() => null) as MediaItem | null
    if (item) return item
  }
  // No answer, or one cut short, leaves it unknown whether it was kept: sent again, it is kept once.
  if (!response || response.ok) return { problem: 'The map could not be reached.', refused: false }
  const refused = response.status < 500 && response.status !== 408 && response.status !== 429
  if (response.status === 401 || response.status === 409) return { problem: 'Signed out, or in as another account.', refused }
  if (response.status === 413) return { problem: 'Too large to keep.', refused }
  const answer = await response.json().catch(() => null) as { error?: string } | null
  const retryAfterS = Number(response.headers.get('Retry-After'))
  return { problem: answer?.error ?? 'The map could not keep it.', refused, ...(retryAfterS > 0 ? { retryAt: Date.now() + retryAfterS * 1000 } : {}) }
}

/** The takes this browser sent without an account become `account`'s items, as many as its room takes:
 *  how many did and how many are left; none when it sent none, null when the map was not reached. */
export async function claimAnonymousTakes(account: string): Promise<{ claimed: number, left: number } | null> {
  const device = deviceId(false)
  if (!device) return { claimed: 0, left: 0 }
  const response = await fetch('/api/media/claim', { method: 'POST', headers: { 'X-Quietmap-Account': account, 'X-Quietmap-Device': device } }).catch(() => null)
  if (!response?.ok) return null
  return (await response.json().catch(() => null)) as { claimed: number, left: number } | null
}

/** Deletes the account's item `id`: whether it is gone. */
export async function deleteMedia(account: string, id: string): Promise<boolean> {
  const response = await fetch(mediaUrl(id), { method: 'DELETE', headers: { 'X-Quietmap-Account': account } }).catch(() => null)
  return response?.status === 204 || response?.status === 404
}

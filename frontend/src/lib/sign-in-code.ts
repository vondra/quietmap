// The code a sign-in mail carries beside its link (server/src/accounts/store.ts makes and checks it): how
// long it works, for the server and the page alike, and the code this browser waits for, kept in its
// storage while it works, as a phone's app added to the Home Screen is often reloaded while its visitor
// reads the mail in another app.

/** A link, and its code, work this long after they are mailed. */
export const LINK_MS = 15 * 60_000

/** The code a page waits for: the challenge it was answered, the address the mail went to, and when the
 *  code ends by this page's clock (ms). */
export interface AwaitedCode {
  challenge: string
  address: string
  until: number
}

const AWAITED_KEY = 'quietmap.sign-in-code'

/** The code this browser waits for, while it works: none when it ended or never was, or without
 *  storage. */
export function awaitedCode(now = Date.now()): AwaitedCode | null {
  try {
    const kept = JSON.parse(localStorage.getItem(AWAITED_KEY) ?? 'null') as Partial<AwaitedCode> | null
    if (typeof kept?.challenge === 'string' && typeof kept.address === 'string' && typeof kept.until === 'number' && now < kept.until) {
      return kept as AwaitedCode
    }
    localStorage.removeItem(AWAITED_KEY)
  } catch {
    // No storage, or something else kept under the key: no code awaited.
  }
  return null
}

/** Keeps the code awaited; a browser without storage holds it in the panel for the panel's life. */
export function awaitCode(code: AwaitedCode): void {
  try {
    localStorage.setItem(AWAITED_KEY, JSON.stringify(code))
  } catch {
    // The panel holds it.
  }
}

/** Forgets the code awaited: any, or only the one of `challenge`, as another tab may have asked anew. */
export function forgetAwaitedCode(challenge?: string): void {
  try {
    if (challenge === undefined || awaitedCode()?.challenge === challenge) localStorage.removeItem(AWAITED_KEY)
  } catch {
    // Nothing was kept.
  }
}

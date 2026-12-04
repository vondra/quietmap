// The code a sign-in mail carries beside its link (server/src/accounts/store.ts makes and checks it): how
// long it works and how many wrong tries end it, for the server and the page alike, and the code this
// browser waits for, kept in its storage while it works, as a phone's app added to the Home Screen is
// often reloaded while its visitor reads the mail in another app.

/** A link, and its code, work this long after they are mailed. */
export const LINK_MS = 15 * 60_000
/** Wrong codes that end a code, typed only with its challenge, so only by the page that asked for it; its
 *  link stays. A code is one of a million, so five guesses find one code in 200,000 attacked: one in 67,000
 *  for a batch of an address's three links of an hour, one in 4,000 for the 50 mails of a day. Those
 *  counters are softer than they read: a link used frees its address's place among the three, and the
 *  day's mails are counted in the server's process, from zero again after a restart. */
export const WRONG_CODES_A_CODE = 5

/** The code a page waits for: the challenge it was answered, the address the mail went to, when the code
 *  ends by this page's clock (ms), and the wrong codes typed for it. */
export interface AwaitedCode {
  challenge: string
  address: string
  until: number
  misses: number
}

const AWAITED_KEY = 'quietmap.sign-in-code'

/** The code this browser waits for, while it works: none when it ended, was used or never was, or
 *  without storage. */
export function awaitedCode(now = Date.now()): AwaitedCode | null {
  try {
    const kept = JSON.parse(localStorage.getItem(AWAITED_KEY) ?? 'null') as Partial<AwaitedCode> | null
    if (typeof kept?.challenge === 'string' && typeof kept.address === 'string' && typeof kept.until === 'number'
      && typeof kept.misses === 'number' && now < kept.until && kept.misses < WRONG_CODES_A_CODE) return kept as AwaitedCode
    localStorage.removeItem(AWAITED_KEY)
  } catch {
    // No storage, or something else kept under the key: no code awaited.
  }
  return null
}

/** Keeps the code awaited, or forgets it with null; a browser without storage holds it in the panel for
 *  the panel's life. */
export function awaitCode(code: AwaitedCode | null): void {
  try {
    if (code) localStorage.setItem(AWAITED_KEY, JSON.stringify(code))
    else localStorage.removeItem(AWAITED_KEY)
  } catch {
    // The panel holds it.
  }
}

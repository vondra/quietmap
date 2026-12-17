// The phone's own browser, for a page opened inside an app (a messenger's or a mail app's own browser),
// where the phone's position or microphone may be kept from the page: its name, and the address that
// opens a page there. An app's browser cannot be told from the phone's own by its name (Telegram's gives
// Safari's on an iPhone and Chrome's on Android), so every iPhone gets Safari's address and every Android
// phone Chrome's, and the address carries a mark: the page it opens knows it was handed over and offers no
// second way out, where in the browser itself the link would only load the page again. Safari's address
// is not documented by Apple; Chrome's intent is, though not for an intent that names Chrome itself, which
// by Chromium's source loads the intent's own address in the tab. Neither was tried by us on an Android
// phone when this was written (2026-12-17).

/** The word in the address of a page opened by `opens`, and its value when the place in that address is
 *  one the phone's position opened: the page then goes on asking the phone, as the page before it did. */
export const HANDED_OVER = 'browser'
export const AT_THE_PHONES_PLACE = 'here'

export interface RealBrowser {
  name: 'Safari' | 'Chrome'
  /** The address that opens `page` (an http or https address) in it, marked as handed over, and whether
   *  from the place the phone's position opened. */
  opens: (page: string, atThePhonesPlace: boolean) => string
}

/** `page` with the mark in its query, before its fragment. */
function marked(page: string, atThePhonesPlace: boolean): string {
  const [address, ...fragment] = page.split('#')
  return `${address}${address.includes('?') ? '&' : '?'}${HANDED_OVER}${atThePhonesPlace ? `=${AT_THE_PHONES_PLACE}` : ''}${fragment.length ? `#${fragment.join('#')}` : ''}`
}

export function realBrowser(userAgent: string): RealBrowser | null {
  if (/iPhone|iPad|iPod/.test(userAgent)) return { name: 'Safari', opens: (page, here) => `x-safari-${marked(page, here)}` }
  if (/Android/.test(userAgent)) {
    return {
      name: 'Chrome',
      // An intent's address ends at its last `#`, so the page's own fragment stays in it; without Chrome,
      // or in Chrome itself, the browser opens the marked page in place.
      opens: (page, here) => {
        const address = marked(page, here)
        return `${address.replace(/^https?/, 'intent')}#Intent;scheme=${new URL(page).protocol.slice(0, -1)};package=com.android.chrome;S.browser_fallback_url=${encodeURIComponent(address)};end`
      },
    }
  }
  return null
}

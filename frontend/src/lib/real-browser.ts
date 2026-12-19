// The phone's own browser, for a page opened inside an app (a messenger's or a mail app's own browser),
// where the phone's position or microphone may be kept from the page: its name, and the address that
// opens a page there. Chrome on Android names itself by the brand "Google Chrome", in a Custom Tab too,
// which is Chrome with its permissions: there the link would only load the page again (a tester on a
// Pixel, 2026-12-17 and 18), so it gets none. An app's own browser names no such brand: Android's WebView
// names "Android WebView", and one given its app's own user agent none (Telegram's on a Pixel gives
// Chrome's name without the WebView's mark). An iPhone's app may give Safari's very name (Telegram's) and
// Safari names no brands, so every iPhone gets Safari's address. The address carries a mark: the page it
// opens knows it was handed over and offers no second way out. Safari's address is not documented by
// Apple; Chrome's intent is.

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

/** The phone's own browser for a page in the browser of `userAgent` and `brands` (`navigator.userAgentData`'s),
 *  or none: the page is in it already, or the device is no phone. */
export function realBrowser(userAgent: string, brands: readonly { brand: string }[] = []): RealBrowser | null {
  if (/iPhone|iPad|iPod/.test(userAgent)) return { name: 'Safari', opens: (page, here) => `x-safari-${marked(page, here)}` }
  if (/Android/.test(userAgent) && !brands.some(({ brand }) => brand === 'Google Chrome')) {
    return {
      name: 'Chrome',
      // An intent's address ends at its last `#`, so the page's own fragment stays in it; without Chrome
      // the browser opens the marked page in place.
      opens: (page, here) => {
        const address = marked(page, here)
        return `${address.replace(/^https?/, 'intent')}#Intent;scheme=${new URL(page).protocol.slice(0, -1)};package=com.android.chrome;S.browser_fallback_url=${encodeURIComponent(address)};end`
      },
    }
  }
  return null
}

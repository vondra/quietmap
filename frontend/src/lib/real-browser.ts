// The phone's own browser, for a page opened inside an app (a messenger's or a mail app's own browser),
// where the phone's position or microphone may be kept from the page: its name, and the address that
// opens a page there. An iPhone's app browsers cannot be told from Safari (Telegram's gives Safari's
// name), so every iPhone gets Safari's address, and the address carries a mark: the page it opens knows
// it was handed over and offers no second way out, where in Safari itself the link would only load the
// page again. An Android app's browser is told by the WebView's mark. Neither address is documented by
// its maker; both are tried on phones.

/** The word in the address of a page opened by `opens`. */
export const HANDED_OVER = 'browser'

export interface RealBrowser {
  name: 'Safari' | 'Chrome'
  /** The address that opens `page` (an http or https address) in it, marked as handed over. */
  opens: (page: string) => string
}

/** `page` with the mark in its query, before its fragment. */
function marked(page: string): string {
  const [address, ...fragment] = page.split('#')
  return `${address}${address.includes('?') ? '&' : '?'}${HANDED_OVER}${fragment.length ? `#${fragment.join('#')}` : ''}`
}

export function realBrowser(userAgent: string): RealBrowser | null {
  if (/iPhone|iPad|iPod/.test(userAgent)) return { name: 'Safari', opens: page => `x-safari-${marked(page)}` }
  if (/Android/.test(userAgent) && /; wv\)/.test(userAgent)) {
    return {
      name: 'Chrome',
      // An intent's address ends at its last `#`, so the page's own fragment stays in it; without Chrome,
      // the app's browser opens the page again.
      opens: page => `${marked(page).replace(/^https?/, 'intent')}#Intent;scheme=${new URL(page).protocol.slice(0, -1)};package=com.android.chrome;S.browser_fallback_url=${encodeURIComponent(marked(page))};end`,
    }
  }
  return null
}

// The phone's own browser, for a page opened inside an app (a messenger's or a mail app's own browser),
// where the phone's position or microphone may be kept from the page: its name, and the address that
// opens a page there. An iPhone's app browsers cannot be told from Safari (Telegram's gives Safari's
// name), so every iPhone gets Safari's address, which in Safari opens the page anew; an Android app's
// is told by the WebView's mark. Neither address is documented by its maker; both are tried on phones.

export interface RealBrowser {
  name: 'Safari' | 'Chrome'
  /** The address that opens `page` (an http or https address) in it. */
  opens: (page: string) => string
}

export function realBrowser(userAgent: string): RealBrowser | null {
  if (/iPhone|iPad|iPod/.test(userAgent)) return { name: 'Safari', opens: page => `x-safari-${page}` }
  if (/Android/.test(userAgent) && /; wv\)/.test(userAgent)) {
    return {
      name: 'Chrome',
      // An intent's address ends at its last `#`, so the page's own fragment stays in it; without Chrome,
      // the app's browser opens the page again.
      opens: page => `${page.replace(/^https?/, 'intent')}#Intent;scheme=${new URL(page).protocol.slice(0, -1)};package=com.android.chrome;S.browser_fallback_url=${encodeURIComponent(page)};end`,
    }
  }
  return null
}

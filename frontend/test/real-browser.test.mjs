// The phone's own browser and the address that opens a page there, from the names real browsers give; the
// address carries the mark of the hand-over with the page's own query and fragment.
import assert from 'node:assert/strict'
import test from 'node:test'

import { realBrowser } from '../src/lib/real-browser.ts'

const SAFARI = 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_7 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Mobile/15E148 Safari/604.1'
const INSTAGRAM_IPHONE = 'Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/21F90 Instagram 336.0.0.26.90'
/** Chrome 158's on a Pixel 9a (2026-12-18). */
const CHROME_ANDROID = 'Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Mobile Safari/537.36'
const WEBVIEW_ANDROID = 'Mozilla/5.0 (Linux; Android 14; Pixel 9a Build/AP2A; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/158.0.0.0 Mobile Safari/537.36'
const CHROME_DESKTOP = 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.0.0 Safari/537.36'

test('an iPhone opens the page in Safari, from an app whose browser gives Safari\'s name too, the word and the view kept', () => {
  for (const userAgent of [SAFARI, INSTAGRAM_IPHONE]) {
    const browser = realBrowser(userAgent)
    assert.equal(browser?.name, 'Safari')
    assert.equal(browser?.opens('https://quietmap.org/?record#lat=47.6&lng=-122.3&z=5', false), 'x-safari-https://quietmap.org/?record&browser#lat=47.6&lng=-122.3&z=5')
    assert.equal(browser?.opens('https://quietmap.org/#lat=47.6&d=47.6,-122.3', false), 'x-safari-https://quietmap.org/?browser#lat=47.6&d=47.6,-122.3')
    // A place the phone's position opened says so, for the page there to go on asking the phone.
    assert.equal(browser?.opens('https://quietmap.org/#lat=47.6&d=47.6,-122.3', true), 'x-safari-https://quietmap.org/?browser=here#lat=47.6&d=47.6,-122.3')
    assert.equal(browser?.opens('https://quietmap.org/', false), 'x-safari-https://quietmap.org/?browser')
  }
})

test('an Android phone opens the page in Chrome, from an app whose browser gives Chrome\'s name too, its place kept before the intent\'s own fragment', () => {
  // Telegram's browser on a Pixel gave Chrome's own name, without the WebView's mark (2026-12-17); a WebView
  // names its own brand under its app's user agent too; Firefox names none.
  for (const [userAgent, brands] of [
    [WEBVIEW_ANDROID, [{ brand: 'Chromium' }, { brand: 'Android WebView' }]],
    ['Mozilla/5.0 (Linux; Android 17; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0.8127.92 Mobile Safari/537.36', [{ brand: 'Android WebView' }]],
    ['Mozilla/5.0 (Android 16; Mobile; rv:146.0) Gecko/146.0 Firefox/146.0', []],
  ]) {
    const browser = realBrowser(userAgent, brands)
    assert.equal(browser?.name, 'Chrome')
    assert.equal(
      browser?.opens('https://quietmap.org/?record#lat=47.6&d=47.6,-122.3', true),
      'intent://quietmap.org/?record&browser=here#lat=47.6&d=47.6,-122.3#Intent;scheme=https;package=com.android.chrome;S.browser_fallback_url=https%3A%2F%2Fquietmap.org%2F%3Frecord%26browser%3Dhere%23lat%3D47.6%26d%3D47.6%2C-122.3;end',
    )
  }
})

test('Chrome on Android, in its tab or a Custom Tab, and a desktop\'s browser are the browser itself', () => {
  // Chrome's brands, as Chrome tells them; a link to Chrome there only loads the page again (a Pixel, 2026-12-18).
  assert.equal(realBrowser(CHROME_ANDROID, [{ brand: 'Chromium' }, { brand: 'Google Chrome' }, { brand: 'Not.A/Brand' }]), null)
  assert.equal(realBrowser(CHROME_DESKTOP), null)
})

// /?record on a phone whose browser does not give the position, or the microphone, as an app's own
// browser may not (a messenger's, a mail app's): each case leaves one control under the search field. A
// browser that asks its visitor only in a tap gets the tap's button; one that refuses, the way to the
// phone's own browser, the word still in the address for it and a mark with it, so that the page opened
// there, or a browser that is the phone's own, says where to allow it and offers no way round again; a
// position too coarse takes the map there, where the visitor opens the place; and a place opened by hand
// records as any. How an ask ended is said to a screen reader and the focus goes on to the microphone. A
// microphone the browser keeps is asked for once a tap, and offers the phone's own browser the same way.
// A position or a microphone allowed after the refusal is seen without loading the page again.
import { expect, test, type Page } from '@playwright/test'
import { ERROR_REPORT_URL, type ErrorReport } from '../src/lib/error-report'
import { signedInMap } from './media-server'
import {
  HANDED, IPHONE, PHONE, POINT, RECORD_LINK, STANDING, afterPaint, canvasCenter, expectFiled, microphone, pngCenterPixel, popupRequests, startRecording, stop,
  swipeDown,
} from './support'

const shot = (name: string) => ({ path: test.info().outputPath(`${name}.png`) })
const askButton = (page: Page) => page.getByTestId('record-here').getByRole('button', { name: 'Use my location' })
/** As Safari: the browser's word on a permission is told as it is when asked, and no change of it. */
const toldWithoutChange = (page: Page) => page.addInitScript(() => {
  const told = navigator.permissions.query.bind(navigator.permissions)
  navigator.permissions.query = async name => {
    const status = await told(name)
    return { state: status.state, set onchange(_: unknown) {} } as PermissionStatus
  }
})

test.describe('an iPhone whose browser refuses the position', () => {
  test.use({ ...IPHONE, permissions: ['microphone'] })

  test('the page offers Safari, the word still in the address and a mark with it, and says nothing to read', async ({ page }) => {
    await signedInMap(page, { signedIn: false })
    await page.goto(RECORD_LINK)
    const here = page.getByTestId('record-here')
    // The link names what works there and not here.
    const link = here.getByRole('link', { name: 'Open in Safari for location and recording', exact: true })
    await expect(link).toBeVisible()
    // What went wrong is said to a screen reader, once; the screen shows the way out alone.
    await expect(here.getByRole('alert')).toHaveText("The position is not allowed for the map: allow it in the browser's settings.")
    expect(new URL(page.url()).search).toBe('?record')
    expect(await link.getAttribute('href')).toBe(`x-safari-${page.url().replace('?record', '?record&browser')}`)
    await expect(page.getByTestId('where-standing-said')).toBeEmpty()
    await page.screenshot(shot('refused-iphone'))
  })

  test('the page Safari opened by that link offers it no more: it says where to allow the position', async ({ page }) => {
    await signedInMap(page, { signedIn: false })
    await page.goto(RECORD_LINK.replace('?record', '?record&browser'))
    const here = page.getByTestId('record-here')
    await expect(here.getByRole('alert')).toHaveText("The position is not allowed for the map: allow it at the icon beside the address.")
    await expect(here.getByRole('link')).toHaveCount(0)
    // The mark left the address, which may be copied; the tab knows it through a reload.
    expect(new URL(page.url()).search).toBe('?record')
    await page.screenshot(shot('refused-in-safari-iphone'))
    await page.reload()
    await expect(here.getByRole('alert')).toBeVisible()
    await expect(here.getByRole('link')).toHaveCount(0)
  })
})

test.describe('an Android phone whose browser refuses the position', () => {
  // Chrome's own name, as Telegram's browser on Android gives it too: the page cannot tell them apart.
  test.use({ ...PHONE, permissions: ['microphone'] })

  test('the page offers Chrome, once: the page Chrome opens says where to allow the position, and a place opened by hand records there', async ({ page }) => {
    test.setTimeout(60_000)
    const { anonymous } = await signedInMap(page, { signedIn: false })
    await page.goto(RECORD_LINK)
    const here = page.getByTestId('record-here')
    const link = here.getByRole('link', { name: 'Open in Chrome for location and recording', exact: true })
    await expect(link).toBeVisible()
    // The page's own address, the mark in it, before the intent's own fragment and again as its fallback.
    const marked = page.url().replace('?record', '?record&browser')
    expect(await link.getAttribute('href')).toBe(`${marked.replace('http', 'intent')}#Intent;scheme=http;package=com.android.chrome;S.browser_fallback_url=${encodeURIComponent(marked)};end`)
    await page.screenshot(shot('refused-android'))
    // In Chrome itself the intent opens its own address in place: the marked page, which offers no way round.
    await page.goto(RECORD_LINK.replace('?record', '?record&browser'))
    await expect(here.getByRole('alert')).toHaveText("The position is not allowed for the map: allow it at the icon beside the address.")
    await expect(here.getByRole('link')).toHaveCount(0)
    await page.screenshot(shot('refused-in-chrome-android'))
    const { x, y } = await canvasCenter(page)
    await page.touchscreen.tap(x, y)
    await expect(microphone(page)).toBeVisible()
    // The place open, the word left the address: a reload or a copied link opens the place.
    expect(new URL(page.url()).search).toBe('')
    const [place] = await popupRequests(page)
    await startRecording(page)
    await stop(page)
    await expectFiled(anonymous, { lat: place.lat, lng: place.lng })
  })
})

test.describe('a browser that comes to allow the position it refused, the page not loaded again', () => {
  /** The page handed to the phone's own browser, which refuses the position without asking, as for a site
   *  blocked in its settings: the sentence that says where to allow it. */
  async function refusedByTheBrowser(page: Page) {
    const browser = await page.context().newCDPSession(page)
    const { targetInfo } = await browser.send('Target.getTargetInfo')
    await browser.send('Browser.setPermission', { permission: { name: 'geolocation' }, setting: 'denied', browserContextId: targetInfo.browserContextId })
    await signedInMap(page, { signedIn: false })
    await page.goto(RECORD_LINK.replace('?record', '?record&browser'))
    await expect(page.getByTestId('record-here').getByRole('alert')).toHaveText(/allow it at the icon beside the address\.$/)
  }

  test.describe('Chrome on Android, which tells the change', () => {
    test.use({ ...PHONE, permissions: ['microphone'] })

    test('allowed at the icon beside the address, the phone is asked at once and its place opens', async ({ page, context }) => {
      await refusedByTheBrowser(page)
      await context.setGeolocation(STANDING)
      await context.grantPermissions(['microphone', 'geolocation'])
      await expect(microphone(page)).toHaveText('Record')
      await expect(page.getByTestId('record-here')).toHaveCount(0)
    })
  })

  test.describe('Safari, which tells no change', () => {
    test.use({ ...IPHONE, permissions: ['microphone'] })

    test('the page shown again looks: the browser ready to ask again, the button that asks is back', async ({ page, context }) => {
      await toldWithoutChange(page)
      await refusedByTheBrowser(page)
      await context.clearPermissions()
      await page.waitForTimeout(300)
      await expect(page.getByTestId('record-here').getByRole('alert')).toBeVisible()
      await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')))
      await expect(askButton(page)).toBeVisible()
      await expect(page.getByTestId('record-here').getByRole('alert')).toHaveCount(0)
    })
  })
})

test.describe('a browser that comes to allow the microphone it refused, the page not loaded again', () => {
  /** The place open where the phone stands, at `link`, and its microphone refused without a question, as
   *  for a site blocked in the browser's settings: the tap says where to allow it. */
  async function microphoneRefused(page: Page, link: string) {
    const browser = await page.context().newCDPSession(page)
    const { targetInfo } = await browser.send('Target.getTargetInfo')
    await browser.send('Browser.setPermission', { permission: { name: 'microphone' }, setting: 'denied', browserContextId: targetInfo.browserContextId })
    // The test browser's fake question gives the microphone whatever its setting says: here it refuses what is denied.
    await page.addInitScript(() => {
      const ask = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices)
      navigator.mediaDevices.getUserMedia = async constraints => {
        if ((await navigator.permissions.query({ name: 'microphone' })).state === 'denied') throw new DOMException('Permission denied', 'NotAllowedError')
        return ask(constraints)
      }
    })
    await signedInMap(page, { signedIn: false })
    await page.goto(link)
    await microphone(page).tap()
    await expect(page.getByTestId('place-media').getByRole('alert')).toHaveText(/^The microphone is not allowed for the map/)
  }

  // A desktop's width on a touch screen, a tablet's: the place's card.
  for (const [screen, device] of Object.entries({ phone: PHONE, wide: { ...PHONE, viewport: { width: 1280, height: 720 }, isMobile: false, userAgent: undefined } })) {
    test.describe(`Chrome, which tells the change, on a ${screen} screen`, () => {
      test.use({ ...device, permissions: ['geolocation'], geolocation: STANDING })

      test('allowed at the icon beside the address, the place offers Record again, and only a tap records', async ({ page, context }) => {
        await microphoneRefused(page, RECORD_LINK)
        await page.screenshot(shot(`microphone-refused-${screen}`))
        await context.grantPermissions(['geolocation', 'microphone'])
        const media = page.getByTestId('place-media')
        await expect(media.getByRole('alert')).toHaveCount(0)
        await expect(media.getByRole('link')).toHaveCount(0)
        await expect(microphone(page)).toHaveText('Record')
        await expect(page.getByTestId('recording-waits')).toHaveCount(0)
        await page.screenshot(shot(`microphone-allowed-${screen}`))
        await startRecording(page)
        await stop(page)
      })
    })
  }

  test.describe('Safari, which tells no change', () => {
    test.use({ ...IPHONE, permissions: ['geolocation'], geolocation: STANDING })

    test('the page shown again looks: allowed, the place offers Record again', async ({ page, context }) => {
      await toldWithoutChange(page)
      await microphoneRefused(page, RECORD_LINK.replace('?record', '?record&browser'))
      await context.grantPermissions(['geolocation', 'microphone'])
      await page.waitForTimeout(300)
      const refusal = page.getByTestId('place-media').getByRole('alert')
      await expect(refusal).toBeVisible()
      await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')))
      await expect(refusal).toHaveCount(0)
      await expect(microphone(page)).toBeEnabled()
      await expect(page.getByTestId('recording-waits')).toHaveCount(0)
    })
  })
})

test.describe('a phone that gives its position late, in a tap or coarsely', () => {
  test.use({ ...PHONE, permissions: ['microphone'] })

  test('a browser that asks its visitor only in a tap gets the tap: one button, then the place with its microphone', async ({ page }) => {
    // Asked as the page starts, the browser neither asks its visitor nor answers; asked in a tap, it tells.
    await page.addInitScript(([latitude, longitude]) => {
      navigator.geolocation.watchPosition = found => {
        if (navigator.userActivation.isActive) setTimeout(() => found({ coords: { latitude, longitude, accuracy: 8 }, timestamp: Date.now() } as GeolocationPosition), 100)
        return 1
      }
    }, [POINT.lat, POINT.lng])
    await signedInMap(page, { signedIn: false })
    await page.goto(RECORD_LINK)
    const ask = askButton(page)
    await expect(page.getByTestId('record-here')).toHaveText('Use my location')
    // A button to press says nothing of being busy.
    await expect(ask).not.toHaveAttribute('aria-busy')
    await page.screenshot(shot('asking-phone'))
    await page.waitForTimeout(1000)
    expect(await popupRequests(page)).toEqual([])
    await ask.tap()
    await expect(microphone(page)).toBeVisible()
    await expect(page.getByTestId('record-here')).toHaveCount(0)
    await expect.poll(() => popupRequests(page)).toEqual([{ lat: POINT.lat, lng: POINT.lng }])
    // Said to a screen reader, and the focus goes from the button to the microphone that replaced it.
    await expect(page.getByTestId('where-standing-said')).toHaveText('The place where you stand is open.')
    await expect(microphone(page)).toBeFocused()
  })

  /** /?record on a phone that knows its position only to 679 m (what Brave gave a tester on a Pixel), the
   *  20 s it is given passed on the page's clock, from the ask; the map dark, for the ring's white edges. */
  async function coarselyFound(page: Page) {
    await page.context().grantPermissions(['microphone', 'geolocation'])
    await page.context().setGeolocation({ ...STANDING, accuracy: 679 })
    await signedInMap(page, { signedIn: false })
    await page.clock.install()
    await page.goto('/?record#lat=40&lng=0&z=4&bm=terrain')
    await expect(askButton(page)).toBeVisible()
    await page.waitForTimeout(1500)
    await page.clock.fastForward(20_000)
    await expect(page.getByTestId('where-standing-said')).toHaveText('Your position was not found. Open your place on the map.')
  }
  // A sighted visitor sees where to look. The fix stands in the middle of the room under the search field;
  // how much bluer than red the map is there tells the circle's light fill (a little) from its edge (much).
  const fix = { x: 390 / 2, y: 120 + (844 - 120) / 2 }
  const pixel = async (page: Page, x: number) => pngCenterPixel(page, await page.screenshot({ clip: { x: x - 1, y: fix.y - 1, width: 3, height: 3 } }))
  const blueOverRed = async (page: Page, x: number) => {
    const [red, , blue] = await pixel(page, x)
    return blue - red
  }

  test('a position known only to 679 m opens no place: the map goes there and draws its circle, whole; a tap in it opens the place, and the circle is gone for good', async ({ page }) => {
    await coarselyFound(page)
    await expect(page.getByTestId('record-here')).toHaveText('Use my location')
    expect(await popupRequests(page)).toEqual([])
    await expect.poll(() => Number(new URLSearchParams(new URL(page.url()).hash.slice(1)).get('lat'))).toBeCloseTo(POINT.lat, 1)
    expect(Number(new URLSearchParams(new URL(page.url()).hash.slice(1)).get('z'))).toBeGreaterThan(11)
    // The word stays for another browser.
    expect(new URL(page.url()).search).toBe('?record')
    await expect.poll(() => blueOverRed(page, fix.x + 40)).toBeGreaterThan(0)
    // The ring is whole on the screen, 12 px from its sides, not cut by them.
    expect(await blueOverRed(page, 12)).toBeGreaterThan(100)
    expect(await blueOverRed(page, 390 - 12)).toBeGreaterThan(100)
    // Its blue has a white edge, which sets it off from any colour of the map and the noise under it.
    expect(Math.min(...(await pixel(page, 12 - 3)).slice(0, 3))).toBeGreaterThan(200)
    await page.screenshot(shot('coarse-phone'))
    // A tap in the circle opens the place, with the button that records.
    await page.touchscreen.tap(fix.x + 30, fix.y + 20)
    await expect(microphone(page)).toHaveText('Record')
    await expect(page.getByTestId('record-here')).toHaveCount(0)
    await page.screenshot(shot('coarse-place-opened-phone'))
    // The place closed again, the circle does not come back: the visitor chose, and the phone may know better since.
    await swipeDown(page.getByTestId('mobile-detail-sheet').getByRole('button', { name: /^(Collapse|Expand)$/ }))
    await expect(page.getByTestId('open-place')).toHaveCount(0)
    await page.waitForTimeout(500)
    expect(await blueOverRed(page, fix.x + 40)).toBeLessThanOrEqual(0)
  })

  test('asked again, the circle stays while the phone is asked, and goes when the wait passes without a fix', async ({ page }) => {
    await coarselyFound(page)
    await expect.poll(() => blueOverRed(page, fix.x + 40)).toBeGreaterThan(0)
    // The phone tells its position no more.
    await page.context().setGeolocation(null)
    await askButton(page).tap()
    await expect(page.getByTestId('record-here').locator('.animate-pulse')).toBeVisible()
    await afterPaint(page)
    expect(await blueOverRed(page, fix.x + 40)).toBeGreaterThan(0)
    await page.clock.fastForward(20_000)
    await expect.poll(() => blueOverRed(page, fix.x + 40)).toBeLessThanOrEqual(0)
  })

  test('a sharp fix after a coarse one opens the place, the visitor having touched nothing: the map\'s own move to the circle ends no wait', async ({ page, context }) => {
    await context.grantPermissions(['microphone', 'geolocation'])
    await context.setGeolocation({ ...STANDING, accuracy: 500 })
    await signedInMap(page, { signedIn: false })
    await page.clock.install()
    await page.goto('/?record#lat=40&lng=0&z=4')
    await expect(askButton(page)).toBeVisible()
    await page.waitForTimeout(1500)
    await page.clock.fastForward(20_000)
    await expect(page.getByTestId('where-standing-said')).toHaveText('Your position was not found. Open your place on the map.')
    await expect.poll(() => Number(new URLSearchParams(new URL(page.url()).hash.slice(1)).get('z'))).toBeGreaterThan(11)
    // Five seconds on, the GPS has the phone.
    await page.clock.fastForward(5_000)
    await context.setGeolocation(STANDING)
    await expect(microphone(page)).toBeVisible()
    await expect.poll(() => popupRequests(page)).toEqual([{ lat: POINT.lat, lng: POINT.lng }])
  })

  test('the locate button pressed while the page asks: a fix known to 200 m, the map\'s move to its circle, then a sharp fix opens the place', async ({ page, context }) => {
    await context.grantPermissions(['microphone', 'geolocation'])
    await context.setGeolocation({ ...STANDING, accuracy: 200 })
    await signedInMap(page, { signedIn: false })
    await page.clock.install()
    await page.goto(RECORD_LINK)
    await expect(askButton(page)).toBeVisible()
    // The control follows the phone at its zoom; the page's move to the circle, at the same zoom, is not the visitor's.
    await page.getByRole('button', { name: 'Show my location' }).tap()
    await expect(page.locator('.maplibregl-user-location-dot')).toBeVisible()
    await page.clock.fastForward(20_000)
    await expect(page.getByTestId('where-standing-said')).toHaveText('Your position was not found. Open your place on the map.')
    await page.clock.fastForward(5_000)
    await context.setGeolocation(STANDING)
    await expect(microphone(page)).toBeVisible()
  })

  test('a first fix that comes after the page\'s wait, known only to 500 m, still takes the map to its circle', async ({ page }) => {
    await page.addInitScript(([latitude, longitude]) => {
      navigator.geolocation.watchPosition = found => {
        setTimeout(() => found({ coords: { latitude, longitude, accuracy: 500 }, timestamp: Date.now() } as GeolocationPosition), 21_000)
        return 1
      }
    }, [POINT.lat, POINT.lng])
    await signedInMap(page, { signedIn: false })
    await page.clock.install()
    await page.goto('/?record#lat=40&lng=0&z=4')
    await expect(askButton(page)).toBeVisible()
    await page.clock.fastForward(21_000)
    await expect.poll(() => Number(new URLSearchParams(new URL(page.url()).hash.slice(1)).get('lat'))).toBeCloseTo(POINT.lat, 1)
    expect(Number(new URLSearchParams(new URL(page.url()).hash.slice(1)).get('z'))).toBeGreaterThan(11)
    expect(await popupRequests(page)).toEqual([])
  })

  test('a position that comes after the browser\'s own wait passed, the question still open, is taken', async ({ page }) => {
    // The browser says after 20 s that it has none, as some do with their question unanswered; the
    // visitor allows it and the phone answers at 25 s.
    await page.addInitScript(([latitude, longitude]) => {
      navigator.geolocation.watchPosition = (found, failed) => {
        setTimeout(() => failed?.({ code: 3, PERMISSION_DENIED: 1, POSITION_UNAVAILABLE: 2, TIMEOUT: 3, message: 'late' }), 20_000)
        setTimeout(() => found({ coords: { latitude, longitude, accuracy: 8 }, timestamp: Date.now() } as GeolocationPosition), 25_000)
        return 1
      }
    }, [POINT.lat, POINT.lng])
    await signedInMap(page)
    await page.clock.install()
    await page.goto('/?record')
    await expect(askButton(page)).toBeVisible()
    // The page's own wait ends 20 s from the ask, whatever the browser answers; the fix after it is taken.
    await page.clock.fastForward(20_000)
    await expect(page.getByTestId('where-standing-said')).toHaveText('Your position was not found. Open your place on the map.')
    await expect(askButton(page)).toBeVisible()
    await page.clock.fastForward(5_000)
    await expect(microphone(page)).toBeVisible()
    await expect(page.getByTestId('record-here')).toHaveCount(0)
  })

  test('a position known to 35 m, as indoors, is taken after the 20 s', async ({ page, context }) => {
    await context.grantPermissions(['microphone', 'geolocation'])
    await context.setGeolocation({ ...STANDING, accuracy: 35 })
    await signedInMap(page)
    await page.clock.install()
    await page.goto('/?record')
    await expect(askButton(page)).toBeVisible()
    await page.waitForTimeout(1500)
    await page.clock.fastForward(20_000)
    await expect(microphone(page)).toBeVisible()
    await expect(page.getByTestId('record-here')).toHaveCount(0)
  })
})


test.describe('Safari, opened by the hand-over of the place the phone opened, refusing the position', () => {
  test.use({ ...IPHONE, permissions: ['microphone'] })

  test('the page says where to allow the position, and the place is the visitor\'s: a take is filed at it', async ({ page }) => {
    test.setTimeout(60_000)
    const { anonymous } = await signedInMap(page, { signedIn: false })
    await page.goto(HANDED)
    await expect(page.getByTestId('record-here').getByRole('alert')).toHaveText("The position is not allowed for the map: allow it at the icon beside the address.")
    await expect(page.getByTestId('record-here').getByRole('link')).toHaveCount(0)
    await page.screenshot(shot('handed-over-refused-iphone'))
    await startRecording(page)
    await stop(page)
    await expectFiled(anonymous, { lat: POINT.lat, lng: POINT.lng })
  })
})

test.describe('Safari, opened by that hand-over, whose tab cannot keep the mark', () => {
  test.use({ ...IPHONE, permissions: ['microphone', 'geolocation'], geolocation: STANDING })

  test('a place then picked by hand takes the phone\'s word out of the mark in the address', async ({ page }) => {
    await page.addInitScript(() => {
      const set = Storage.prototype.setItem
      Storage.prototype.setItem = function (this: Storage, ...kept: [string, string]) {
        if (this === window.sessionStorage) throw new DOMException('No room', 'QuotaExceededError')
        set.apply(this, kept)
      }
    })
    await signedInMap(page, { signedIn: false })
    await page.goto(HANDED)
    await expect(microphone(page)).toBeVisible()
    expect(new URL(page.url()).search).toBe('?browser=here')
    const { x, y } = await canvasCenter(page)
    await page.touchscreen.tap(x + 100, y - 100)
    await expect.poll(() => popupRequests(page)).toHaveLength(2)
    expect(new URL(page.url()).search).toBe('?browser')
  })
})

test.describe('an iPhone whose browser keeps the microphone', () => {
  test.use({ ...IPHONE, permissions: ['geolocation'], geolocation: STANDING })

  test('a worklet that hands no samples over ends the take with the way out, not at 0:00 for good', async ({ page, context }) => {
    await context.grantPermissions(['geolocation', 'microphone'])
    // The audio runs and the recorder's node never gives a block.
    await page.addInitScript(() => {
      window.AudioWorkletNode = class extends GainNode {
        port = new MessageChannel().port1
        constructor(context: BaseAudioContext) { super(context) }
      } as unknown as typeof AudioWorkletNode
    })
    await signedInMap(page, { signedIn: false })
    await page.goto(RECORD_LINK)
    await microphone(page).tap()
    // Not shown as recording before a block came.
    await expect(page.getByTestId('recording-waits')).toBeVisible()
    await expect(page.getByTestId('recording-time')).toHaveCount(0)
    await expect(page.getByTestId('place-media').getByRole('link', { name: 'Open in Safari to record', exact: true })).toBeVisible({ timeout: 8_000 })
    await expect(microphone(page)).toBeEnabled()
  })

  for (const [how, without] of [
    ['has no audio worklet', () => Object.defineProperty(AudioContext.prototype, 'audioWorklet', { get: () => undefined })],
    ['cannot load the recorder\'s worklet', () => { AudioWorklet.prototype.addModule = () => Promise.reject(new Error('not loaded')) }],
  ] as const) {
    test(`a browser that ${how} ends the tap with the way to Safari, and the microphone can be tapped again`, async ({ page, context }) => {
      await context.grantPermissions(['geolocation', 'microphone'])
      await page.addInitScript(without)
      await signedInMap(page, { signedIn: false })
      await page.goto(RECORD_LINK)
      await microphone(page).tap()
      await expect(page.getByTestId('place-media').getByRole('link', { name: 'Open in Safari' })).toBeVisible()
      // The take's row is gone and the microphone is not held by a take that cannot end.
      await expect(page.getByTestId('recording-waits')).toHaveCount(0)
      await expect(microphone(page)).toBeEnabled()
    })
  }

  test('the hand-over of the place the phone opened says so: the page Safari opens goes on asking the phone, and a take after a walk is filed where it stood', async ({ page, context }) => {
    test.setTimeout(60_000)
    await context.grantPermissions(['geolocation', 'microphone'])
    // The app's browser gives the position and keeps the microphone; the page opened by its link, Safari's, has both.
    await page.addInitScript(() => {
      if (new URLSearchParams(location.search).has('browser')) return
      navigator.mediaDevices.getUserMedia = async () => { throw new DOMException('Permission denied', 'NotAllowedError') }
    })
    const { anonymous } = await signedInMap(page, { signedIn: false })
    await page.goto(RECORD_LINK)
    await microphone(page).tap()
    const handOver = await page.getByTestId('place-media').getByRole('link', { name: 'Open in Safari' }).getAttribute('href')
    // Safari is another browser: what the app's browser kept for its tab is not there.
    await page.evaluate(() => sessionStorage.clear())
    await page.goto(handOver!.replace('x-safari-', ''))
    // Handed over to record: the microphone is the button with its word.
    await expect(microphone(page)).toHaveText('Record')
    await context.setGeolocation({ latitude: POINT.lat + 0.003, longitude: POINT.lng, accuracy: 8 })
    await page.waitForTimeout(300)
    await startRecording(page)
    await stop(page)
    await expectFiled(anonymous, { lat: expect.closeTo(POINT.lat + 0.003, 5) })
  })

  test('the tap asks for the microphone once and the place offers Safari', async ({ page }) => {
    // Refused at once, as a browser refuses that never asks its visitor, or whose own question is on its way.
    await page.addInitScript(() => {
      const asked = window as unknown as { microphoneAsked: number }
      asked.microphoneAsked = 0
      navigator.mediaDevices.getUserMedia = async () => {
        asked.microphoneAsked++
        throw new DOMException('Permission denied', 'NotAllowedError')
      }
    })
    await signedInMap(page, { signedIn: false })
    await page.goto(RECORD_LINK)
    // The refusal is told to the map's server with what the page saw since the tap, and nothing of the place.
    const told = page.waitForRequest(sent => new URL(sent.url()).pathname === ERROR_REPORT_URL)
    await microphone(page).tap()
    const report = (await told).postDataJSON() as ErrorReport
    expect(report.message).toMatch(/^Microphone NotAllowedError: after \d+ ms; visible; (not )?focused; audio (running|suspended); since the tap: no event; address kept$/)
    expect(report.page).toBe('/')
    const link = page.getByTestId('place-media').getByRole('link', { name: 'Open in Safari' })
    await expect(link).toBeVisible()
    // The focus goes from the microphone to the way out, and a screen reader is told why.
    await expect(link).toBeFocused()
    // The reason is on the screen at this first tap, beside the way out, not kept for a screen reader alone.
    await expect(page.getByTestId('place-media').getByRole('alert')).toHaveText(/^The microphone is not allowed for the map/)
    await expect(page.getByTestId('place-media').locator('.sr-only [role="alert"]')).toHaveCount(0)
    // The place is in the address Safari opens.
    expect(await link.getAttribute('href')).toBe(`x-safari-${page.url().replace('/#', '/?browser=here#')}`)
    expect(page.url()).toContain('&d=')
    await page.screenshot(shot('microphone-kept-iphone'))
    // Asked again by itself, a browser's question closed as it opened.
    await page.waitForTimeout(3500)
    expect(await page.evaluate(() => (window as unknown as { microphoneAsked: number }).microphoneAsked)).toBe(1)
    await expect(microphone(page)).toBeEnabled()
    // In Safari, opened by that link, the place says where to allow the microphone and offers no way round.
    await page.goto(new URL(page.url()).pathname + '?browser' + new URL(page.url()).hash)
    await microphone(page).tap()
    await expect(page.getByTestId('place-media').getByRole('alert')).toHaveText("The microphone is not allowed for the map: allow it at the icon beside the address.")
    await expect(page.getByTestId('place-media').getByRole('link')).toHaveCount(0)
  })
})

// /?record on a phone whose browser does not give the position, or the microphone, as an app's own
// browser may not (a messenger's, a mail app's): each case leaves one control under the search field and
// no sentence. A browser that asks its visitor only in a tap gets the tap's button; one that refuses, the
// way to the phone's own browser, the word still in the address for it; a position too coarse takes the
// map there, where the visitor opens the place; and a place opened by hand records as any, its take filed
// there. A microphone the browser keeps offers the phone's own browser too, and is asked for once a tap.
import { expect, test, type Page } from '@playwright/test'
import { signedInMap } from './media-server'
import { IPHONE, PHONE, POINT, canvasCenter, mapUrl, popupRequests } from './support'

/** The address of a task's link, with the map's view at the test's point and no place named. */
const LINK = `/?record${mapUrl(POINT).slice(1)}`
/** An Android app's own browser, by its name. */
const APP_ON_ANDROID = { ...PHONE, userAgent: PHONE.userAgent.replace(')', '; wv)') }
const STANDING = { latitude: POINT.lat, longitude: POINT.lng, accuracy: 8 }
const shot = (name: string) => ({ path: test.info().outputPath(`${name}.png`) })
const microphone = (page: Page) => page.getByTestId('open-place').getByRole('button', { name: 'Record the sound here' })
const askButton = (page: Page) => page.getByTestId('record-here').getByRole('button', { name: 'Use my location' })

test.describe('an iPhone whose browser refuses the position', () => {
  test.use({ ...IPHONE, permissions: ['microphone'] })

  test('the page offers Safari, the word still in the address, and says nothing', async ({ page }) => {
    await signedInMap(page, { signedIn: false })
    await page.goto(LINK)
    const here = page.getByTestId('record-here')
    await expect(here).toHaveText('Open in Safari')
    const link = here.getByRole('link', { name: 'Open in Safari' })
    expect(new URL(page.url()).search).toBe('?record')
    expect(await link.getAttribute('href')).toBe(`x-safari-${page.url()}`)
    await page.screenshot(shot('refused-iphone'))
  })
})

test.describe('an Android app\'s browser that refuses the position', () => {
  test.use({ ...APP_ON_ANDROID, permissions: ['microphone'] })

  test('the page offers Chrome', async ({ page }) => {
    await signedInMap(page, { signedIn: false })
    await page.goto(LINK)
    const link = page.getByTestId('record-here').getByRole('link', { name: 'Open in Chrome' })
    await expect(link).toBeVisible()
    expect(await link.getAttribute('href')).toMatch(/^intent:\/\/127\.0\.0\.1:4173\/\?record#lat=.*#Intent;scheme=http;package=com\.android\.chrome;S\.browser_fallback_url=http%3A%2F%2F127\.0\.0\.1%3A4173%2F%3Frecord%23lat.*;end$/)
    await page.screenshot(shot('refused-android-app'))
  })
})

test.describe('a phone\'s own browser that refuses the position', () => {
  test.use({ ...PHONE, permissions: ['microphone'] })

  test('the map is left as any visitor\'s, and a place opened by hand records, its take filed there', async ({ page }) => {
    test.setTimeout(60_000)
    const { anonymous } = await signedInMap(page, { signedIn: false })
    await page.goto(LINK)
    await expect(page.locator('canvas.maplibregl-canvas')).toBeVisible()
    await page.waitForTimeout(1000)
    await expect(page.getByTestId('record-here')).toHaveCount(0)
    await expect(page.getByRole('alert')).toHaveCount(0)
    await page.screenshot(shot('refused-phone'))
    const { x, y } = await canvasCenter(page)
    await page.touchscreen.tap(x, y)
    await expect(microphone(page)).toBeVisible()
    // The place open, the word left the address: a reload or a copied link opens the place.
    expect(new URL(page.url()).search).toBe('')
    const [place] = await popupRequests(page)
    await microphone(page).tap()
    await expect(page.getByTestId('place-media').getByTestId('recording-time')).toHaveText(/^0:0[2-9]$/, { timeout: 15_000 })
    await page.getByTestId('place-media').getByRole('button', { name: 'Stop' }).tap()
    await expect.poll(() => anonymous.length, { timeout: 30_000 }).toBe(1)
    expect(anonymous[0].about).toMatchObject({ lat: place.lat, lng: place.lng })
  })
})

test.describe('a phone that gives its position late, in a tap or coarsely', () => {
  test.use({ ...PHONE, permissions: ['microphone'] })

  test('a browser that asks its visitor only in a tap gets the tap: one button, then the place with its microphone', async ({ page }) => {
    // Asked as the page starts, the browser neither asks its visitor nor answers; asked in a tap, it tells.
    await page.addInitScript(([latitude, longitude]) => {
      navigator.geolocation.watchPosition = found => {
        if (navigator.userActivation.isActive) setTimeout(() => found({ coords: { latitude, longitude, accuracy: 8 } } as GeolocationPosition), 100)
        return 1
      }
    }, [POINT.lat, POINT.lng])
    await signedInMap(page, { signedIn: false })
    await page.goto(LINK)
    const ask = askButton(page)
    await expect(page.getByTestId('record-here')).toHaveText('Use my location')
    await expect(ask).toHaveAttribute('aria-busy', 'true')
    await page.screenshot(shot('asking-phone'))
    await page.waitForTimeout(1000)
    expect(await popupRequests(page)).toEqual([])
    await ask.tap()
    await expect(microphone(page)).toBeVisible()
    await expect(page.getByTestId('record-here')).toHaveCount(0)
    await expect.poll(() => popupRequests(page)).toEqual([{ lat: POINT.lat, lng: POINT.lng }])
  })

  test('a position known only to 500 m opens no place: the map goes there, and the button asks again', async ({ page, context }) => {
    await context.grantPermissions(['microphone', 'geolocation'])
    await context.setGeolocation({ ...STANDING, accuracy: 500 })
    await signedInMap(page, { signedIn: false })
    // The 20 s the phone is given pass on the page's clock, from its first answer.
    await page.clock.install()
    await page.goto('/?record#lat=40&lng=0&z=4')
    const ask = askButton(page)
    await expect(ask).toHaveAttribute('aria-busy', 'true')
    await page.waitForTimeout(1500)
    await page.clock.fastForward(20_000)
    await expect(ask).toHaveAttribute('aria-busy', 'false')
    await expect(page.getByTestId('record-here')).toHaveText('Use my location')
    expect(await popupRequests(page)).toEqual([])
    // The map shows the circle the phone may stand in; the word stays for another browser.
    await expect.poll(() => Number(new URLSearchParams(new URL(page.url()).hash.slice(1)).get('lat'))).toBeCloseTo(POINT.lat, 1)
    expect(Number(new URLSearchParams(new URL(page.url()).hash.slice(1)).get('z'))).toBeGreaterThan(11)
    expect(new URL(page.url()).search).toBe('?record')
    await page.screenshot(shot('coarse-phone'))
    const { x, y } = await canvasCenter(page)
    await page.touchscreen.tap(x, y - 100)
    await expect(microphone(page)).toBeVisible()
    await expect(page.getByTestId('record-here')).toHaveCount(0)
  })

  test('a position that comes after the browser\'s own wait passed, the question still open, is taken', async ({ page }) => {
    // The browser says after 20 s that it has none, as some do with their question unanswered; the
    // visitor allows it and the phone answers at 25 s.
    await page.addInitScript(([latitude, longitude]) => {
      navigator.geolocation.watchPosition = (found, failed) => {
        setTimeout(() => failed?.({ code: 3, PERMISSION_DENIED: 1, POSITION_UNAVAILABLE: 2, TIMEOUT: 3, message: 'late' }), 20_000)
        setTimeout(() => found({ coords: { latitude, longitude, accuracy: 8 } } as GeolocationPosition), 25_000)
        return 1
      }
    }, [POINT.lat, POINT.lng])
    await signedInMap(page)
    await page.clock.install()
    await page.goto('/?record')
    const ask = askButton(page)
    await expect(ask).toHaveAttribute('aria-busy', 'true')
    await page.clock.fastForward(20_000)
    await expect(ask).toHaveAttribute('aria-busy', 'true')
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
    await expect(askButton(page)).toHaveAttribute('aria-busy', 'true')
    await page.waitForTimeout(1500)
    await page.clock.fastForward(20_000)
    await expect(microphone(page)).toBeVisible()
    await expect(page.getByTestId('record-here')).toHaveCount(0)
  })
})

test.describe('an iPhone whose browser keeps the microphone', () => {
  test.use({ ...IPHONE, permissions: ['geolocation'], geolocation: STANDING })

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
    await page.goto(LINK)
    await microphone(page).tap()
    const link = page.getByTestId('place-media').getByRole('link', { name: 'Open in Safari' })
    await expect(link).toBeVisible()
    await expect(page.getByRole('alert')).toHaveCount(0)
    // The place is in the address Safari opens.
    expect(await link.getAttribute('href')).toMatch(/^x-safari-http:\/\/127\.0\.0\.1:4173\/#.*&d=/)
    await page.screenshot(shot('microphone-kept-iphone'))
    // Asked again by itself, a browser's question closed as it opened.
    await page.waitForTimeout(3500)
    expect(await page.evaluate(() => (window as unknown as { microphoneAsked: number }).microphoneAsked)).toBe(1)
    await expect(microphone(page)).toBeEnabled()
  })
})

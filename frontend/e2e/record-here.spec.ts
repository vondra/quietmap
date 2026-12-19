// The address that records where the visitor stands, /?record, which a task's link and the map on a
// phone's home screen open, in a real browser with Chromium's fake microphone and position, the server
// mocked. Whatever the browser does with the phone's position, the page shows a control and no sentence:
// the place where the phone stands with its microphone, one tap from a take; a button that asks in a tap;
// the way to the phone's own browser; or the map, where a place opened by hand has the microphone (the
// answers that are not the position: record-without-position.spec.ts; where a take is filed:
// take-place.spec.ts). A desktop, and an address without the word, ask the phone nothing.
import { readFileSync } from 'node:fs'
import { expect, test, type Page } from '@playwright/test'
import { signedInMap, wavOf } from './media-server'
import { IPHONE, PHONE, POINT, RECORD_LINK, STANDING, WEBVIEW_BRANDS, brandsNamed, mapUrl, microphone, popupRequests, setForTheMap } from './support'

/** Where the installed map starts (public/manifest.webmanifest). */
const START = JSON.parse(readFileSync(new URL('../public/manifest.webmanifest', import.meta.url), 'utf8')).start_url as string

const shot = (name: string) => ({ path: test.info().outputPath(`${name}.png`) })
/** How often the page asked the phone where it stands. */
const countPositionWatches = (page: Page) => page.addInitScript(() => {
  const watch = navigator.geolocation.watchPosition.bind(navigator.geolocation)
  const asked = window as unknown as { positionWatches: number }
  asked.positionWatches = 0
  navigator.geolocation.watchPosition = (...given) => {
    asked.positionWatches++
    return watch(...given)
  }
})
const positionWatches = (page: Page) => page.evaluate(() => (window as unknown as { positionWatches: number }).positionWatches)
test.describe('phone', () => {
  test.use({ ...PHONE, permissions: ['microphone', 'geolocation'], geolocation: STANDING })

  test('signed in, the map opens where the phone stands and one tap on its microphone records there until Stop, kept with the account', async ({ page, context }) => {
    test.setTimeout(120_000)
    await countPositionWatches(page)
    const { sent } = await signedInMap(page)
    // A phone's fixes wander: each a few metres from the last.
    let fixes = 0
    const wander = setInterval(() => {
      fixes++
      void context.setGeolocation({ ...STANDING, latitude: POINT.lat + 0.00004 * Math.sin(fixes), longitude: POINT.lng + 0.00006 * Math.cos(fixes) }).catch(() => {})
    }, 300)
    try {
      await page.goto('/?record')
      const button = microphone(page)
      await expect(button).toBeVisible()
      // Come to record, the visitor finds the one control that does, wide and with its word; no icon to guess.
      await expect(button).toHaveText('Record')
      expect((await button.boundingBox())!.width).toBeGreaterThan(300)
      expect((await button.boundingBox())!.height).toBeGreaterThanOrEqual(44)
      await expect(page.getByRole('button', { name: 'Record the sound here' })).toHaveCount(1)
      // Nothing to read or press before the tap, and the word left the address: a reload or a copied
      // link opens this place.
      await expect(page.getByTestId('record-here')).toHaveCount(0)
      expect(new URL(page.url()).search).toBe('')
      await page.screenshot(shot('record-here-phone'))
      // The place first opened stays, its microphone ready: a position that opened another place a few
      // metres off would end a take begun at the first.
      const placeOpened = new URL(page.url()).hash
      for (let look = 0; look < 16; look++) {
        await page.waitForTimeout(250)
        expect(await button.isVisible(), `the button at look ${look}`).toBe(true)
      }
      expect(new URL(page.url()).hash).toBe(placeOpened)
      expect(await positionWatches(page)).toBe(1)
      await button.tap()
      const media = page.getByTestId('place-media')
      // It counts up, with no end of its own: the visitor stops it. One thing at a time: the camera
      // would take the microphone from the take.
      await expect(media.getByTestId('recording-time')).toHaveText(/^0:0[2-9]$/, { timeout: 15_000 })
      await expect(page.getByRole('button', { name: 'Add a photo of this place' })).toBeDisabled()
      await page.screenshot(shot('recording-here-phone'))
      await media.getByRole('button', { name: 'Stop' }).tap()
      await expect(media.getByTestId('media-item')).toHaveCount(1, { timeout: 60_000 })
      await page.screenshot(shot('kept-here-phone'))
    } finally {
      clearInterval(wander)
    }
    expect(sent).toHaveLength(1)
    const [kept] = sent
    expect(kept.about.lat).toBeCloseTo(POINT.lat, 3)
    expect(kept.about.lng).toBeCloseTo(POINT.lng, 3)
    const wav = wavOf(kept.body)
    expect(wav.readUInt32LE(40) / 2 / wav.readUInt32LE(24)).toBeGreaterThan(1)
    expect(kept.about.details).toMatchObject({ ended: 'stopped' })
  })

  test('a microphone refused at the first tap leaves the button for the next', async ({ page }) => {
    // The first ask is refused as a phone's own question still open refuses it; the next comes. The
    // browser's word is to ask: allowed, the refusal would be the phone's. An app's own browser.
    await setForTheMap(page, 'microphone', 'prompt')
    await brandsNamed(page, WEBVIEW_BRANDS)
    await page.addInitScript(() => {
      const ask = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices)
      const refused = window as unknown as { microphoneRefusals: number }
      refused.microphoneRefusals = 1
      navigator.mediaDevices.getUserMedia = async constraints => {
        if (refused.microphoneRefusals-- <= 0) return ask(constraints)
        await new Promise(resolve => setTimeout(resolve, 1500))
        throw new DOMException('Permission denied', 'NotAllowedError')
      }
    })
    await signedInMap(page)
    await page.goto('/?record')
    const button = microphone(page)
    await button.tap()
    await expect(page.getByText('The microphone is not allowed for the map')).toBeVisible()
    // An app's own browser on Android: the way to Chrome, once, beside the reason.
    await expect(page.getByTestId('place-media').getByRole('link', { name: 'Open in Chrome to record', exact: true })).toBeVisible()
    await expect(button).toBeVisible()
    await button.tap()
    await expect(page.getByTestId('place-media').getByTestId('recording-time')).toHaveText(/^0:\d\d$/)
  })

  test('the recorder\'s own file comes with the page, before any tap', async ({ page }) => {
    await signedInMap(page)
    const worklet = page.waitForRequest(request => /\/assets\/recorder-worklet-.*\.js$/.test(new URL(request.url()).pathname))
    await page.goto(RECORD_LINK)
    await worklet
  })

  test('a link that names the place the phone opened, followed in the same tab, asks the phone nothing', async ({ page }) => {
    await countPositionWatches(page)
    await signedInMap(page)
    await page.goto('/?record')
    await expect(microphone(page)).toBeVisible()
    // Another address of the same place: a new page, not the reload that goes on watching.
    await page.goto(`/?link=1${new URL(page.url()).hash}`)
    await expect(microphone(page)).toBeVisible()
    // Nor did this address come to record: the microphone is the place's icon, as for any visitor.
    await expect(microphone(page)).toHaveText('')
    await page.waitForTimeout(1500)
    expect(await positionWatches(page)).toBe(0)
  })

  test('an address without the word asks the phone nothing', async ({ page }) => {
    await countPositionWatches(page)
    await signedInMap(page)
    await page.goto(mapUrl(POINT))
    await expect(page.locator('canvas.maplibregl-canvas')).toBeVisible()
    await page.waitForTimeout(1500)
    expect(await positionWatches(page)).toBe(0)
    await expect(page.getByTestId('record-here')).toHaveCount(0)
    expect(await popupRequests(page)).toEqual([])
  })
})

for (const [name, phone] of Object.entries({ iPhone: IPHONE, Pixel: PHONE })) {
  test.describe(`${name}, signed out`, () => {
    test.use({ ...phone, permissions: ['microphone', 'geolocation'], geolocation: STANDING })

    test('the installed map opens at the place where the phone stands, ready to record, with no take started', async ({ page }) => {
      await page.addInitScript(() => {
        const ask = navigator.mediaDevices.getUserMedia.bind(navigator.mediaDevices)
        const asked = window as unknown as { microphoneAsked: number }
        asked.microphoneAsked = 0
        navigator.mediaDevices.getUserMedia = constraints => {
          asked.microphoneAsked++
          return ask(constraints)
        }
      })
      await signedInMap(page, { signedIn: false })
      await page.goto(START)
      await expect.poll(() => popupRequests(page)).toEqual([{ lat: POINT.lat, lng: POINT.lng }])
      await expect(microphone(page)).toBeVisible()
      await expect(page.getByTestId('record-here')).toHaveCount(0)
      // The bar under an installed app's status bar is the app's alone: in a browser it covers nothing.
      await expect(page.locator('.status-bar-backdrop')).toBeHidden()
      await expect(page.getByTestId('recording-time')).toHaveCount(0)
      expect(await page.evaluate(() => (window as unknown as { microphoneAsked: number }).microphoneAsked)).toBe(0)
      await page.screenshot(shot(`start-${name}`))
    })

    test('a place in the address that does not parse does not stop the start', async ({ page }) => {
      await signedInMap(page, { signedIn: false })
      await page.goto(`${START}#d=not,a-place`)
      await expect.poll(() => popupRequests(page)).toEqual([{ lat: POINT.lat, lng: POINT.lng }])
    })

    for (const [kind, mark] of [['a point', ''], ['a house number', ',address']]) {
      test(`a place the address names, ${kind}, is the one it opens, not where the phone stands`, async ({ page }) => {
        await countPositionWatches(page)
        await signedInMap(page, { signedIn: false })
        const named = { lat: POINT.lat + 0.002, lng: POINT.lng }
        await page.goto(`${START}#lat=${named.lat}&lng=${named.lng}&z=14&d=${named.lat},${named.lng}${mark}`)
        const asked = mark ? { ...named, address: true } : named
        await expect.poll(() => popupRequests(page)).toEqual([asked])
        await expect(page.getByTestId('open-place')).toBeVisible()
        // The phone's position, found at once here, had it been asked for, would have opened by now.
        await page.waitForTimeout(1500)
        expect(await popupRequests(page)).toEqual([asked])
        expect(await positionWatches(page)).toBe(0)
        await expect(page.getByTestId('record-here')).toHaveCount(0)
      })
    }
  })
}

test.describe('desktop', () => {
  test.use({ permissions: ['microphone', 'geolocation'], geolocation: STANDING })

  test('a desktop, which has no microphone button, opens the address as any link and asks for no position', async ({ page }) => {
    await countPositionWatches(page)
    await signedInMap(page)
    const account = page.waitForResponse(response => new URL(response.url()).pathname === '/api/me')
    await page.goto('/?record')
    await account
    await expect(page.locator('canvas.maplibregl-canvas')).toBeVisible()
    await expect(page.getByTestId('record-here')).toHaveCount(0)
    await expect(page.getByTestId('open-place')).toHaveCount(0)
    expect(await positionWatches(page)).toBe(0)
    await page.screenshot(shot('record-here-desktop'))
  })
})
